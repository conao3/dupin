use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use std::collections::{HashMap, HashSet};

use dupin_js_runtime::row::{RowAction, RowEffect, Source, is_dictionary_url};
use dupin_js_runtime::{
    Acted, CataloguePage, Diagnostic, Environment, Exports, FilterHit, FilterInput, Handled, PageContext,
    Reason, Row, RunError, Sources, ViewAnswer,
};
use dupin_plugin_protocol::{MAX_RESPONSE_BYTES, is_web_url};
use dupin_spawn::{Child, Command, Stdio};

use crate::wire::{self, Answer, Call, FromHelper, Preferences, ToHelper};

const GRACE: Duration = Duration::from_millis(150);
const TICK: Duration = Duration::from_millis(5);
const HANDSHAKE: Duration = Duration::from_secs(5);
const MAX_WAITING: usize = 64;
const IDLE: Duration = Duration::from_secs(120);
const WATCH: Duration = Duration::from_secs(1);
const RESTING_CPU: Duration = Duration::from_millis(250);
const MAX_RESIDENT: usize = 8;
const FOOTPRINT_ALLOWANCE: u64 = 64 * 1024 * 1024;
const SOURCE_COPIES_WHILE_COMPILING: u64 = 4;
const BYTECODE_COPIES_WHILE_RUNNING: u64 = 2;

pub type Launcher = Box<dyn Fn() -> io::Result<Command> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostRequest {
    pub run: u64,
    pub call: u32,
}

pub trait Services: Send + Sync {
    fn call(
        &self,
        request: HostRequest,
        op: &str,
        args: &[u8],
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Vec<u8>;
    fn ended(&self, run: u64, answered: &[u32]) {
        let _ = (run, answered);
    }
    fn opens(&self, url: &str) -> bool {
        let _ = url;
        false
    }
}

pub struct NoServices;

impl Services for NoServices {
    fn call(
        &self,
        _request: HostRequest,
        _op: &str,
        _args: &[u8],
        _deadline: Instant,
        _cancelled: &AtomicBool,
    ) -> Vec<u8> {
        br#"{"error":{"code":"unavailable","message":"host services are unavailable here"}}"#.to_vec()
    }
}

#[derive(Clone)]
pub struct Compiled {
    entry: String,
    modules: Arc<[(String, Box<[u8]>)]>,
    name: u64,
    domain: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Bundled,
    Own,
}

static NEXT_COMPILE: AtomicU64 = AtomicU64::new(1);

const BUNDLED: u64 = 0;

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Compiled")
            .field("entry", &self.entry)
            .finish_non_exhaustive()
    }
}

impl Compiled {
    #[cfg(feature = "testing")]
    pub fn empty() -> Self {
        let name = NEXT_COMPILE.fetch_add(1, Ordering::Relaxed);
        Self {
            entry: dupin_js_runtime::DEFAULT_ENTRY.into(),
            modules: Arc::from([]),
            name,
            domain: name,
        }
    }

    pub fn entry(&self) -> &str {
        &self.entry
    }

    fn modules(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.modules
            .iter()
            .map(|(name, bytecode)| (name.as_str(), &bytecode[..]))
    }
}

pub struct Host {
    shared: Arc<Shared>,
}

struct Shared {
    launch: Launcher,
    environment: Option<Environment>,
    clock: Clock,
    tick: Duration,
    workers: Arc<Workers>,
    state: Mutex<State>,
    released: Condvar,
    next_call: AtomicU64,
}

#[derive(Default)]
struct State {
    slots: HashMap<u64, Slot>,
    reaping: bool,
}

#[derive(Default)]
struct Slot {
    helper: Option<Helper>,
    busy: bool,
    waiting: usize,
    idle_since: Option<Instant>,
}

impl Slot {
    fn is_unused(&self) -> bool {
        self.helper.is_none() && !self.busy && self.waiting == 0
    }
}

#[derive(Clone, Copy)]
enum Work {
    Compile,
    Search,
    Items,
    View,
    Action,
    Event,
    Filter,
}

impl Work {
    fn doing(self) -> &'static str {
        match self {
            Work::Compile => "compiling the package",
            Work::Search => "search",
            Work::Items => "items",
            Work::View => "the view",
            Work::Action => "the action",
            Work::Event => "the event handler",
            Work::Filter => "the filter",
        }
    }

    fn whose(self) -> &'static str {
        match self {
            Work::Compile => "the compile's",
            Work::Search => "search's",
            Work::Items => "items'",
            Work::View => "the view's",
            Work::Action => "the action's",
            Work::Event => "the event handler's",
            Work::Filter => "the filter's",
        }
    }
}

impl Host {
    pub fn new(launch: Launcher) -> Self {
        Self::fixed(launch, None)
    }

    pub fn fixed(launch: Launcher, environment: Option<Environment>) -> Self {
        Self::ticking(launch, environment, TICK)
    }

    pub fn replaying(launch: Launcher, environment: Option<Environment>) -> Self {
        Self::build(
            launch,
            environment,
            TICK,
            Clock::Processor {
                origin: Instant::now(),
                spent: Mutex::default(),
            },
        )
    }

    pub(crate) fn ticking(launch: Launcher, environment: Option<Environment>, tick: Duration) -> Self {
        Self::build(launch, environment, tick, Clock::Wall)
    }

    fn build(launch: Launcher, environment: Option<Environment>, tick: Duration, clock: Clock) -> Self {
        Self {
            shared: Arc::new(Shared {
                launch,
                environment,
                clock,
                tick,
                workers: Arc::default(),
                state: Mutex::default(),
                released: Condvar::new(),
                next_call: AtomicU64::new(1),
            }),
        }
    }

    pub fn now(&self) -> Instant {
        self.shared.clock.now()
    }

    pub fn compile(
        &self,
        sources: &Sources,
        trust: Trust,
        limit: Duration,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<Compiled, RunError> {
        let (modules, tail) = wire::spans(sources.files().map(|(name, source)| (name, source.as_bytes())));
        let bytes: u64 = tail.iter().map(|part| part.len() as u64).sum();
        let allowance = dupin_js_runtime::COMPILE_HEAP_BYTES as u64 + SOURCE_COPIES_WHILE_COMPILING * bytes;
        let request = Request {
            entry: sources.entry(),
            package: None,
            modules,
            tail,
            call: Call::Compile,
            work: Work::Compile,
            allowance,
        };
        let (answer, tail) = self.alone(request, None, |now| now + limit, is_cancelled, &no_services())?;
        let Answer::Compiled { modules } = answer else {
            return Err(mismatch());
        };
        let modules = wire::split(modules, &tail).map_err(|error| {
            RunError::Failed(host_error(format!(
                "the extension host returned a package Dupin can't read: {error}"
            )))
        })?;
        let name = NEXT_COMPILE.fetch_add(1, Ordering::Relaxed);
        Ok(Compiled {
            entry: sources.entry().into(),
            modules: modules
                .into_iter()
                .map(|(name, bytecode)| (name, Box::from(bytecode)))
                .collect(),
            name,
            domain: match trust {
                Trust::Bundled => BUNDLED,
                Trust::Own => name,
            },
        })
    }

    pub fn check(
        &self,
        package: &Compiled,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<Exports, RunError> {
        let request = Request::run(package, Call::Check, Work::Search);
        match self.call(package.domain, request, deadline, is_cancelled, &no_services())? {
            (Answer::Checked { exports }, _) => Ok(exports),
            _ => Err(mismatch()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn items(
        &self,
        package: &Compiled,
        cursor: Option<&str>,
        reason: Reason,
        preferences: &Preferences,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<CataloguePage, RunError> {
        let call = Call::Items {
            cursor: cursor.map(str::to_owned),
            reason,
            preferences: preferences.clone(),
        };
        let request = Request::run(package, call, Work::Items);
        catalogue_page(
            self.call(package.domain, request, deadline, is_cancelled, services)?,
            package,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn items_alone(
        &self,
        solo: &mut Solo,
        package: &Compiled,
        cursor: Option<&str>,
        reason: Reason,
        preferences: &Preferences,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<CataloguePage, RunError> {
        let call = Call::Items {
            cursor: cursor.map(str::to_owned),
            reason,
            preferences: preferences.clone(),
        };
        let request = Request::run(package, call, Work::Items);
        catalogue_page(
            self.solo(
                solo,
                request,
                Some(deadline),
                |_| deadline,
                is_cancelled,
                services,
            )?,
            package,
        )
    }

    pub fn search(
        &self,
        package: &Compiled,
        query: &str,
        limit: usize,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<Vec<Row>, RunError> {
        let limit = limit.min(dupin_js_runtime::MAX_ROWS) as u32;
        let call = Call::Search {
            query: query.into(),
            limit,
        };
        match self.call(
            package.domain,
            Request::run(package, call, Work::Search),
            deadline,
            is_cancelled,
            services,
        )? {
            (Answer::Rows { items }, _) => {
                validate(&items, limit as usize).map_err(|problem| unshowable(problem, package))?;
                issued(
                    items.iter().flat_map(|item| &item.actions),
                    services.as_ref(),
                    package,
                )?;
                Ok(items)
            }
            _ => Err(mismatch()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn view(
        &self,
        package: &Compiled,
        name: &str,
        page: &PageContext,
        preferences: &serde_json::Value,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<ViewAnswer, RunError> {
        let call = Call::View {
            name: name.into(),
            page: Box::new(page.clone()),
            preferences: Preferences::encode(preferences),
        };
        match self.call(
            package.domain,
            Request::run(package, call, Work::View),
            deadline,
            is_cancelled,
            services,
        )? {
            (Answer::View { view }, _) => {
                view.validate().map_err(|problem| unshowable(problem, package))?;
                let (rows, actions): (&[Row], &[RowAction]) = match &view {
                    ViewAnswer::List { rows, .. } => (rows, &[]),
                    ViewAnswer::Detail { actions, .. } => (&[], actions),
                    ViewAnswer::Form(_) => (&[], &[]),
                };
                let offered = rows.iter().flat_map(|row| &row.actions).chain(actions);
                issued(offered, services.as_ref(), package)?;
                Ok(view)
            }
            _ => Err(mismatch()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn action(
        &self,
        package: &Compiled,
        name: &str,
        data: &serde_json::Value,
        page: &PageContext,
        preferences: &serde_json::Value,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<Acted, RunError> {
        let call = Call::Action {
            name: name.into(),
            data: data.clone(),
            page: Box::new(page.clone()),
            preferences: Preferences::encode(preferences),
        };
        match self.alone(
            Request::run(package, call, Work::Action),
            Some(deadline),
            |_| deadline,
            is_cancelled,
            services,
        )? {
            (Answer::Acted { acted }, _) => {
                if let Some(effect) = &acted.effect {
                    effect.validate().map_err(|problem| {
                        RunError::Failed(
                            host_error(format!(
                                "the extension host returned an effect Dupin can't carry out: {problem}"
                            ))
                            .file(package.entry()),
                        )
                    })?;
                }
                Ok(acted)
            }
            _ => Err(mismatch()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn event(
        &self,
        package: &Compiled,
        name: &str,
        event: &serde_json::Value,
        preferences: &serde_json::Value,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<Handled, RunError> {
        let call = Call::Event {
            name: name.into(),
            event: event.clone(),
            preferences: Preferences::encode(preferences),
        };
        match self.alone(
            Request::run(package, call, Work::Event),
            Some(deadline),
            |_| deadline,
            is_cancelled,
            services,
        )? {
            (Answer::Handled { handled }, _) => Ok(handled),
            _ => Err(mismatch()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn filter(
        &self,
        package: &Compiled,
        name: &str,
        input: &FilterInput,
        preferences: &serde_json::Value,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<Vec<FilterHit>, RunError> {
        let call = Call::Filter {
            name: name.into(),
            input: Box::new(input.clone()),
            preferences: Preferences::encode(preferences),
        };
        match self.call(
            package.domain,
            Request::run(package, call, Work::Filter),
            deadline,
            is_cancelled,
            services,
        )? {
            (Answer::Filtered { hits }, _) => Ok(hits),
            _ => Err(mismatch()),
        }
    }

    pub fn helper_pid(&self, package: &Compiled) -> Option<u32> {
        let state = self.shared.lock();
        let helper = state.slots.get(&package.domain)?.helper.as_ref()?;
        Some(helper.child.id())
    }

    pub fn helper_processor_time(&self, package: &Compiled) -> Option<(u32, Duration)> {
        let pid = self.helper_pid(package)?;
        Some((pid, processor_time(pid)?))
    }

    fn call(
        &self,
        domain: u64,
        request: Request<'_>,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<(Answer, Vec<u8>), RunError> {
        let mut lease = self.lease(domain, &request, deadline, is_cancelled)?;
        if is_cancelled() {
            return Err(RunError::Cancelled);
        }
        let id = self.shared.next_call.fetch_add(1, Ordering::Relaxed);
        if lease.helper.as_mut().is_some_and(|helper| !helper.is_idle()) {
            lease.helper = None;
        }
        let helper = match lease.helper.as_mut() {
            Some(helper) => helper,
            None => lease.helper.insert(Helper::start(&self.shared.launch)?),
        };
        let meter = Meter::start(&self.shared.clock, helper, Some(deadline));
        match helper.greet(&request, &meter, self.shared.tick, is_cancelled) {
            Greeting::Ready => {}
            Greeting::Waiting(error) => return Err(error),
            Greeting::Failed(error) => {
                drop(meter);
                lease.helper = None;
                return Err(error);
            }
        }
        let answer = helper.run(id, request, &self.shared, &meter, is_cancelled, services);
        drop(meter);
        if answer.is_err() {
            lease.helper = None;
        }
        settle(answer)
    }

    fn alone(
        &self,
        request: Request<'_>,
        greet_by: Option<Instant>,
        deadline: impl FnOnce(Instant) -> Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<(Answer, Vec<u8>), RunError> {
        self.solo(
            &mut Solo::default(),
            request,
            greet_by,
            deadline,
            is_cancelled,
            services,
        )
    }

    fn solo(
        &self,
        solo: &mut Solo,
        request: Request<'_>,
        greet_by: Option<Instant>,
        deadline: impl FnOnce(Instant) -> Instant,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<(Answer, Vec<u8>), RunError> {
        let helper = solo.helper_for(request.package, &self.shared.launch)?;
        let mut meter = Meter::start(&self.shared.clock, helper, greet_by);
        match helper.greet(&request, &meter, self.shared.tick, is_cancelled) {
            Greeting::Ready => {}
            Greeting::Waiting(error) | Greeting::Failed(error) => {
                drop(meter);
                solo.helper = None;
                return Err(error);
            }
        }
        let id = self.shared.next_call.fetch_add(1, Ordering::Relaxed);
        meter.deadline = Some(deadline(meter.now()));
        let answer = helper.run(id, request, &self.shared, &meter, is_cancelled, services);
        drop(meter);
        let answer = settle(answer);
        solo.helper = solo.helper.take().filter(|_| answer.is_ok()).map(Helper::rest);
        answer
    }

    fn lease(
        &self,
        domain: u64,
        request: &Request<'_>,
        deadline: Instant,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<Lease<'_>, RunError> {
        let mut state = self.shared.lock();
        let slot = state.slots.entry(domain).or_default();
        if slot.busy && slot.waiting >= MAX_WAITING {
            return Err(RunError::Failed(
                Diagnostic::new("host-busy", "too many extension calls are waiting")
                    .file(request.entry)
                    .hint("Try again; other extensions are still answering."),
            ));
        }
        slot.waiting += 1;
        loop {
            let slot = state.slots.entry(domain).or_default();
            if !slot.busy {
                slot.waiting -= 1;
                slot.busy = true;
                return Ok(Lease {
                    helper: slot.helper.take(),
                    domain,
                    shared: &self.shared,
                });
            }
            if is_cancelled() {
                slot.waiting -= 1;
                return Err(RunError::Cancelled);
            }
            if self.shared.clock.now() >= deadline {
                slot.waiting -= 1;
                return Err(RunError::Failed(deadline_passed(request.work, request.entry)));
            }
            state = self
                .shared
                .released
                .wait_timeout(state, self.shared.tick)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }
}

struct Request<'a> {
    entry: &'a str,
    package: Option<u64>,
    modules: Vec<wire::ModuleSpan>,
    tail: Vec<&'a [u8]>,
    call: Call,
    work: Work,
    allowance: u64,
}

impl<'a> Request<'a> {
    fn run(package: &'a Compiled, call: Call, work: Work) -> Self {
        let (modules, tail) = wire::spans(package.modules());
        let bytes: u64 = tail.iter().map(|part| part.len() as u64).sum();
        Self {
            entry: package.entry(),
            package: Some(package.name),
            modules,
            tail,
            call,
            work,
            allowance: BYTECODE_COPIES_WHILE_RUNNING * bytes,
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct Lease<'a> {
    helper: Option<Helper>,
    domain: u64,
    shared: &'a Arc<Shared>,
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        let slot = state.slots.entry(self.domain).or_default();
        slot.helper = self.helper.take().map(Helper::rest);
        slot.busy = false;
        slot.idle_since = Some(Instant::now());
        let resident = state.slots.values().filter(|slot| slot.helper.is_some()).count();
        if resident > MAX_RESIDENT {
            let oldest = state
                .slots
                .iter_mut()
                .filter(|(domain, slot)| **domain != self.domain && slot.helper.is_some())
                .min_by_key(|(_, slot)| slot.idle_since);
            if let Some((_, slot)) = oldest {
                slot.helper = None;
            }
        }
        state.slots.retain(|_, slot| !slot.is_unused());
        if !state.slots.is_empty() && !state.reaping {
            state.reaping = spawn_reaper(Arc::downgrade(self.shared));
        }
        drop(state);
        self.shared.released.notify_all();
    }
}

fn spawn_reaper(shared: Weak<Shared>) -> bool {
    std::thread::Builder::new()
        .name("extension-host-reaper".into())
        .spawn(move || {
            loop {
                std::thread::sleep(WATCH);
                let Some(shared) = shared.upgrade() else { return };
                let mut state = shared.lock();
                for slot in state.slots.values_mut() {
                    let idle = slot.idle_since.is_some_and(|since| since.elapsed() >= IDLE);
                    if idle || slot.helper.as_mut().is_some_and(|helper| !helper.is_idle()) {
                        slot.helper = None;
                    }
                }
                state.slots.retain(|_, slot| !slot.is_unused());
                if state.slots.is_empty() {
                    state.reaping = false;
                    return;
                }
            }
        })
        .is_ok()
}

#[derive(Default)]
pub struct Solo {
    package: Option<u64>,
    helper: Option<Helper>,
}

impl Solo {
    fn helper_for(&mut self, package: Option<u64>, launch: &Launcher) -> Result<&mut Helper, RunError> {
        let started_for_another = self.package != package;
        if self
            .helper
            .as_mut()
            .is_some_and(|helper| started_for_another || !helper.is_idle())
        {
            self.helper = None;
        }
        self.package = package;
        let helper = match self.helper.take() {
            Some(helper) => helper,
            None => Helper::start(launch)?,
        };
        Ok(self.helper.insert(helper))
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn pid(&self) -> Option<u32> {
        self.helper.as_ref().map(|helper| helper.child.id())
    }
}

struct Helper {
    child: Child,
    socket: Arc<Mutex<UnixStream>>,
    replies: mpsc::Receiver<(FromHelper, Vec<u8>)>,
    started: Instant,
    greeted: bool,
    held: wire::Held<()>,
    footprint_limit: u64,
    resting_since: Option<Duration>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    fn start(launch: &Launcher) -> Result<Self, RunError> {
        let unavailable = |error: io::Error| {
            RunError::Failed(
                Diagnostic::new(
                    "host-unavailable",
                    format!("couldn't start the extension host: {error}"),
                )
                .hint("Reinstall Dupin if this keeps happening."),
            )
        };
        let (ours, theirs) = UnixStream::pair().map_err(unavailable)?;
        let mut command = launch().map_err(unavailable)?;
        command
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = command.spawn().map_err(unavailable)?;
        let (replies, received) = mpsc::sync_channel(1);
        let mut reader = io::BufReader::new(ours.try_clone().map_err(unavailable)?);
        ours.set_write_timeout(Some(HANDSHAKE)).map_err(unavailable)?;
        std::thread::Builder::new()
            .name("extension-host-replies".into())
            .spawn(move || {
                while let Ok(Some(message)) = wire::read::<FromHelper>(&mut reader) {
                    if replies.send(message).is_err() {
                        return;
                    }
                }
            })
            .map_err(unavailable)?;
        Ok(Self {
            child,
            socket: Arc::new(Mutex::new(ours)),
            replies: received,
            started: Instant::now(),
            greeted: false,
            held: wire::Held::default(),
            footprint_limit: FOOTPRINT_ALLOWANCE + wire::MAX_HELD_BYTES as u64,
            resting_since: None,
        })
    }

    fn greet(
        &mut self,
        request: &Request<'_>,
        meter: &Meter<'_>,
        tick: Duration,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Greeting {
        let refused = |reason: String| {
            RunError::Failed(
                Diagnostic::new(
                    "sandbox-unavailable",
                    format!("the extension host can't run extensions safely: {reason}"),
                )
                .hint("Dupin runs extensions only inside its sandbox."),
            )
        };
        let didnt_start =
            || Greeting::Failed(RunError::Failed(host_error("the extension host didn't start")));
        while !self.greeted {
            match self.replies.recv_timeout(tick) {
                Ok((FromHelper::Hello { version, engine }, _))
                    if version == wire::VERSION && engine == dupin_js_runtime::engine_version() =>
                {
                    self.greeted = true;
                }
                Ok((FromHelper::Hello { .. }, _)) => {
                    return Greeting::Failed(RunError::Failed(
                        host_error("the extension host is from another Dupin build")
                            .hint("Quit and reopen Dupin after an update."),
                    ));
                }
                Ok((FromHelper::Refused { reason }, _)) => return Greeting::Failed(refused(reason)),
                Ok((FromHelper::Done { .. } | FromHelper::Host { .. }, _))
                | Err(RecvTimeoutError::Disconnected) => {
                    return didnt_start();
                }
                Err(RecvTimeoutError::Timeout) => {
                    if meter.since(self.started) >= HANDSHAKE {
                        return didnt_start();
                    }
                    if is_cancelled() {
                        return Greeting::Waiting(RunError::Cancelled);
                    }
                    if meter.passed(Duration::ZERO) {
                        return Greeting::Waiting(RunError::Failed(
                            Diagnostic::new(
                                "host-starting",
                                format!(
                                    "the extension host was still starting when {} deadline passed",
                                    request.work.whose()
                                ),
                            )
                            .file(request.entry)
                            .hint("Try again; Dupin keeps starting the extension host."),
                        ));
                    }
                }
            }
        }
        Greeting::Ready
    }

    fn rest(mut self) -> Self {
        self.resting_since = processor_time(self.child.id());
        self
    }

    fn is_idle(&mut self) -> bool {
        let quiet = !self.greeted || matches!(self.replies.try_recv(), Err(mpsc::TryRecvError::Empty));
        let pid = self.child.id();
        let rested = self.resting_since.is_none_or(|since| {
            processor_time(pid).is_none_or(|now| now.saturating_sub(since) <= RESTING_CPU)
        });
        let small = footprint(pid).is_none_or(|bytes| bytes <= self.footprint_limit);
        quiet && rested && small && matches!(self.child.try_wait(), Ok(None))
    }

    fn send(&mut self, message: &ToHelper, tail: &[&[u8]]) -> Result<(), RunError> {
        write(&self.socket, message, tail).map_err(|error| {
            RunError::Failed(if error.kind() == io::ErrorKind::InvalidInput {
                Diagnostic::new(
                    "package-too-large",
                    "the package is larger than the extension host accepts",
                )
                .hint("Bundle and minify the extension, and leave out code it doesn't run.")
            } else {
                crashed()
            })
        })
    }

    fn run(
        &mut self,
        id: u64,
        request: Request<'_>,
        shared: &Shared,
        meter: &Meter<'_>,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<(Answer, Vec<u8>), RunError> {
        let mut answer = self.exchange(id, &request, shared, meter, is_cancelled, services)?;
        if matches!(answer.0, Answer::Missing) && request.package.is_some_and(|name| self.held.forget(name)) {
            answer = self.exchange(id, &request, shared, meter, is_cancelled, services)?;
        }
        if matches!(answer.0, Answer::Missing) {
            return Err(mismatch());
        }
        Ok(answer)
    }

    fn exchange(
        &mut self,
        id: u64,
        request: &Request<'_>,
        shared: &Shared,
        meter: &Meter<'_>,
        is_cancelled: &dyn Fn() -> bool,
        services: &Arc<dyn Services>,
    ) -> Result<(Answer, Vec<u8>), RunError> {
        let held = request.package.is_some_and(|name| self.held.run(name).is_some());
        if let Some(name) = request.package.filter(|_| !held) {
            let bytes = request.tail.iter().map(|part| part.len()).sum();
            self.held.hold(name, (), bytes);
        }
        let remaining = meter.remaining();
        let (modules, tail): (_, &[&[u8]]) = if held {
            (None, &[])
        } else {
            (Some(request.modules.clone()), &request.tail)
        };
        let message = ToHelper::Run {
            id,
            deadline_ms: remaining.as_millis() as u64,
            processor_time: matches!(shared.clock, Clock::Processor { .. }),
            entry: request.entry.into(),
            package: request.package,
            modules,
            call: request.call.clone(),
            environment: shared.environment,
        };
        self.send(&message, tail)?;
        let footprint_limit = FOOTPRINT_ALLOWANCE + wire::MAX_HELD_BYTES as u64 + request.allowance;
        self.footprint_limit = footprint_limit;
        let mut cancelled = None;
        let mut requests = Requests::new(services.clone(), id, self.socket.clone(), shared.workers.clone());
        loop {
            match self.replies.recv_timeout(shared.tick) {
                Ok((
                    FromHelper::Done {
                        id: done,
                        answer,
                        answered,
                    },
                    tail,
                )) if done == id => {
                    requests.answered = answered;
                    return Ok((answer, tail));
                }
                Ok((FromHelper::Host { id: asking, call, op }, args)) if asking == id => {
                    requests.start(call, op, args, meter.due()).map_err(|problem| {
                        RunError::Failed(host_error(format!(
                            "the extension host broke the rules for host requests: {problem}"
                        )))
                    })?;
                }
                Ok(_) => {
                    return Err(RunError::Failed(host_error(
                        "the extension host answered out of turn",
                    )));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(RunError::Failed(crashed().file(request.entry)));
                }
            }
            let now = Instant::now();
            if cancelled.is_none() && is_cancelled() {
                let _ = self.send(&ToHelper::Cancel { id }, &[]);
                cancelled = Some(Since::now(self.child.id(), now));
            }
            if cancelled.is_some_and(|since| since.elapsed(self.child.id(), now) >= GRACE) {
                return Err(RunError::Cancelled);
            }
            if meter.passed(GRACE) {
                return Err(RunError::Failed(deadline_passed(request.work, request.entry)));
            }
            if footprint(self.child.id()).is_some_and(|bytes| bytes > footprint_limit) {
                return Err(RunError::Failed(
                    Diagnostic::new(
                        "memory-limit",
                        format!(
                            "{} used more memory than the extension host allows",
                            request.work.doing()
                        ),
                    )
                    .file(request.entry)
                    .hint("Build smaller strings and arrays, and return only the items Dupin shows."),
                ));
            }
        }
    }
}

static NEXT_RUN: AtomicU64 = AtomicU64::new(1);

struct Requests {
    services: Arc<dyn Services>,
    cancelled: Arc<AtomicBool>,
    run: u64,
    token: u64,
    socket: Arc<Mutex<UnixStream>>,
    workers: Arc<Workers>,
    last: u32,
    waiting: Arc<AtomicUsize>,
    sent: Arc<Mutex<HashSet<u32>>>,
    answered: Vec<u32>,
}

impl Requests {
    fn new(
        services: Arc<dyn Services>,
        run: u64,
        socket: Arc<Mutex<UnixStream>>,
        workers: Arc<Workers>,
    ) -> Self {
        Self {
            services,
            cancelled: Arc::default(),
            run,
            token: NEXT_RUN.fetch_add(1, Ordering::Relaxed),
            socket,
            workers,
            last: 0,
            waiting: Arc::default(),
            sent: Arc::default(),
            answered: Vec::new(),
        }
    }

    fn start(&mut self, call: u32, op: String, args: Vec<u8>, due: Due) -> Result<(), &'static str> {
        if call != self.last + 1 || call > dupin_js_runtime::MAX_CALLS {
            return Err("a request out of sequence");
        }
        if self.waiting.load(Ordering::Acquire) >= dupin_js_runtime::MAX_PENDING {
            return Err("too many requests waiting");
        }
        if op.len() > dupin_js_runtime::MAX_OP_BYTES || args.len() > dupin_js_runtime::MAX_ARGS_BYTES {
            return Err("a request too large");
        }
        self.last = call;
        self.waiting.fetch_add(1, Ordering::AcqRel);
        let services = self.services.clone();
        let cancelled = self.cancelled.clone();
        let reply = self.reply(call);
        let request = HostRequest {
            run: self.token,
            call,
        };
        let started = self.workers.run(Box::new(move || {
            reply.send(&services.call(request, &op, &args, due.at(), &cancelled));
        }));
        if started.is_err() {
            self.reply(call)
                .send(br#"{"error":{"code":"unavailable","message":"Dupin couldn't start the request"}}"#);
        }
        Ok(())
    }

    fn reply(&self, call: u32) -> Reply {
        Reply {
            run: self.run,
            call,
            socket: self.socket.clone(),
            cancelled: self.cancelled.clone(),
            waiting: self.waiting.clone(),
            sent: self.sent.clone(),
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;

const MAX_IDLE_WORKERS: usize = 4;

#[derive(Default)]
struct Workers {
    idle: Mutex<Vec<mpsc::Sender<Job>>>,
}

impl Workers {
    fn run(self: &Arc<Self>, job: Job) -> io::Result<()> {
        let mut job = job;
        loop {
            let idle = self
                .idle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .pop();
            let Some(worker) = idle else { break };
            match worker.send(job) {
                Ok(()) => return Ok(()),
                Err(mpsc::SendError(returned)) => job = returned,
            }
        }
        let workers = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("extension-host-request".into())
            .spawn(move || {
                let mut next = Some(job);
                while let Some(job) = next.take() {
                    job();
                    let (worker, jobs) = mpsc::channel::<Job>();
                    let Some(workers) = workers.upgrade() else { return };
                    {
                        let mut idle = workers
                            .idle
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if idle.len() >= MAX_IDLE_WORKERS {
                            return;
                        }
                        idle.push(worker);
                    }
                    drop(workers);
                    next = jobs.recv().ok();
                }
            })
            .map(drop)
    }
}

struct Reply {
    run: u64,
    call: u32,
    socket: Arc<Mutex<UnixStream>>,
    cancelled: Arc<AtomicBool>,
    waiting: Arc<AtomicUsize>,
    sent: Arc<Mutex<HashSet<u32>>>,
}

impl Reply {
    fn send(self, json: &[u8]) {
        if !self.cancelled.load(Ordering::Relaxed) {
            self.sent
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(self.call);
            let _ = write(
                &self.socket,
                &ToHelper::Reply {
                    id: self.run,
                    call: self.call,
                },
                &[json],
            );
        }
        self.waiting.fetch_sub(1, Ordering::AcqRel);
    }
}

fn write(socket: &Mutex<UnixStream>, message: &ToHelper, tail: &[&[u8]]) -> io::Result<()> {
    let mut socket = socket.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    wire::write(&mut *socket, message, tail)
}

impl Drop for Requests {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        let sent_and_taken: Vec<u32> = {
            let sent = self.sent.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            self.answered
                .iter()
                .copied()
                .filter(|call| sent.contains(call))
                .collect()
        };
        self.services.ended(self.token, &sent_and_taken);
    }
}

fn no_services() -> Arc<dyn Services> {
    Arc::new(NoServices)
}

enum Greeting {
    Ready,
    Waiting(RunError),
    Failed(RunError),
}

#[cfg(target_os = "macos")]
fn footprint(pid: u32) -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: `usage` is large enough for the RUSAGE_INFO_V2 flavor the call writes.
    let status =
        unsafe { libc::proc_pid_rusage(pid.cast_signed(), libc::RUSAGE_INFO_V2, usage.as_mut_ptr().cast()) };
    // SAFETY: a zero status means the call filled `usage`.
    (status == 0).then(|| unsafe { usage.assume_init() }.ri_phys_footprint)
}

#[derive(Clone, Copy)]
enum Due {
    At(Instant),
    Left(Duration),
}

impl Due {
    fn at(self) -> Instant {
        match self {
            Due::At(at) => at,
            Due::Left(left) => Instant::now() + left,
        }
    }
}

enum Clock {
    Wall,
    Processor { origin: Instant, spent: Mutex<Duration> },
}

impl Clock {
    fn now(&self) -> Instant {
        match self {
            Clock::Wall => Instant::now(),
            Clock::Processor { origin, spent } => {
                *origin + *spent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            }
        }
    }
}

struct Meter<'a> {
    clock: &'a Clock,
    deadline: Option<Instant>,
    pid: u32,
    from: Instant,
    used: Duration,
    last: std::cell::Cell<Duration>,
}

impl<'a> Meter<'a> {
    fn start(clock: &'a Clock, helper: &Helper, deadline: Option<Instant>) -> Self {
        let pid = helper.child.id();
        let used = processor_time(pid).unwrap_or_default();
        Self {
            clock,
            deadline,
            pid,
            from: clock.now(),
            used,
            last: std::cell::Cell::new(used),
        }
    }

    fn now(&self) -> Instant {
        match self.clock {
            Clock::Wall => Instant::now(),
            Clock::Processor { .. } => self.from + self.read().saturating_sub(self.used),
        }
    }

    fn due(&self) -> Due {
        match (self.clock, self.deadline) {
            (Clock::Wall, Some(deadline)) => Due::At(deadline),
            _ => Due::Left(self.remaining()),
        }
    }

    fn passed(&self, grace: Duration) -> bool {
        self.deadline
            .is_some_and(|deadline| self.now() >= deadline + grace)
    }

    fn remaining(&self) -> Duration {
        self.deadline.map_or(Duration::ZERO, |deadline| {
            deadline.saturating_duration_since(self.now())
        })
    }

    fn since(&self, started: Instant) -> Duration {
        match self.clock {
            Clock::Wall => started.elapsed(),
            Clock::Processor { .. } => self.read(),
        }
    }

    fn read(&self) -> Duration {
        if let Some(time) = processor_time(self.pid) {
            self.last.update(|last| last.max(time));
        }
        self.last.get()
    }
}

impl Drop for Meter<'_> {
    fn drop(&mut self) {
        if let Clock::Processor { spent, .. } = self.clock {
            let used = self.read().saturating_sub(self.used);
            *spent.lock().unwrap_or_else(std::sync::PoisonError::into_inner) += used;
        }
    }
}

#[derive(Clone, Copy)]
enum Since {
    Processor(Duration),
    Wall(Instant),
}

impl Since {
    fn now(pid: u32, now: Instant) -> Self {
        processor_time(pid).map_or(Self::Wall(now), Self::Processor)
    }

    fn elapsed(self, pid: u32, now: Instant) -> Duration {
        match self {
            Self::Processor(since) => {
                const EXITED: Duration = Duration::MAX;
                processor_time(pid).map_or(EXITED, |time| time.saturating_sub(since))
            }
            Self::Wall(since) => now.saturating_duration_since(since),
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn processor_time(pid: u32) -> Option<Duration> {
    #[repr(C)]
    struct Timebase {
        numerator: u32,
        denominator: u32,
    }
    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
    }
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: `usage` is large enough for the RUSAGE_INFO_V2 flavor the call writes.
    let status =
        unsafe { libc::proc_pid_rusage(pid.cast_signed(), libc::RUSAGE_INFO_V2, usage.as_mut_ptr().cast()) };
    if status != 0 {
        return None;
    }
    // SAFETY: a zero status means the call filled `usage`.
    let usage = unsafe { usage.assume_init() };
    let mut timebase = Timebase {
        numerator: 0,
        denominator: 0,
    };
    // SAFETY: `timebase` is the struct the call fills.
    if unsafe { mach_timebase_info(&mut timebase) } != 0 || timebase.denominator == 0 {
        return None;
    }
    let mach_ticks = u128::from(usage.ri_user_time) + u128::from(usage.ri_system_time);
    let nanos = mach_ticks * u128::from(timebase.numerator) / u128::from(timebase.denominator);
    Some(Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX)))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn processor_time(_pid: u32) -> Option<Duration> {
    None
}

#[cfg(not(target_os = "macos"))]
fn footprint(_pid: u32) -> Option<u64> {
    None
}

fn validate(items: &[Row], limit: usize) -> Result<(), String> {
    if items.len() > limit {
        return Err(format!("{} rows where {limit} were asked for", items.len()));
    }
    let mut ids = HashSet::new();
    let mut bytes = 0;
    for item in items {
        item.validate(Source::Search)?;
        if !ids.insert(item.id.as_str()) {
            return Err(format!("`{}` is the id of more than one row", item.id));
        }
        bytes += item.text_bytes();
    }
    if bytes > MAX_RESPONSE_BYTES {
        return Err("more text than an answer may carry".into());
    }
    Ok(())
}

fn issued<'a>(
    actions: impl IntoIterator<Item = &'a RowAction>,
    services: &dyn Services,
    package: &Compiled,
) -> Result<(), RunError> {
    let stray = actions.into_iter().any(|action| match &action.effect {
        RowEffect::OpenUrl { url } => !is_web_url(url) && !is_dictionary_url(url) && !services.opens(url),
        _ => false,
    });
    if !stray {
        return Ok(());
    }
    Err(RunError::Failed(
        Diagnostic::new(
            "invalid-url",
            "an `open` action names a link that no reply to this call gave",
        )
        .file(package.entry())
        .hint(
            "Open the `link` of an event `calendar.events` or a reminder `reminders.list` returned, or a link of a contact `contacts.list` or `contacts.get` returned, while answering this query.",
        ),
    ))
}

fn unshowable(problem: String, package: &Compiled) -> RunError {
    RunError::Failed(
        host_error(format!(
            "the extension host returned rows Dupin can't show: {problem}"
        ))
        .file(package.entry()),
    )
}

fn settle(answer: Result<(Answer, Vec<u8>), RunError>) -> Result<(Answer, Vec<u8>), RunError> {
    match answer? {
        (Answer::Cancelled, _) => Err(RunError::Cancelled),
        (Answer::Failed { diagnostic }, _) => Err(RunError::Failed(diagnostic)),
        answer => Ok(answer),
    }
}

fn host_error(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new("host-error", message)
}

fn mismatch() -> RunError {
    host_error("the extension host gave an answer that doesn't fit the call").into()
}

fn catalogue_page(answer: (Answer, Vec<u8>), package: &Compiled) -> Result<CataloguePage, RunError> {
    match answer {
        (Answer::Catalogue { page }, _) => {
            page.validate().map_err(|problem| unshowable(problem, package))?;
            Ok(page)
        }
        _ => Err(mismatch()),
    }
}

fn crashed() -> Diagnostic {
    Diagnostic::new("host-crashed", "the extension host stopped while answering")
        .hint("Dupin starts a new one for the next query. If this keeps happening, simplify the extension.")
}

fn deadline_passed(work: Work, entry: &str) -> Diagnostic {
    let hint = match work {
        Work::Compile => {
            "Bundle the extension into less JavaScript: Dupin stops compiling a package after 2 seconds."
        }
        Work::Search => {
            "Make search return sooner: it runs as the user types, and Dupin stops it after 2 seconds."
        }
        Work::Items => {
            "Make items return sooner: Dupin stops loading a catalogue 2 seconds after it asks, counting every part."
        }
        Work::View => "Make the view return sooner: Dupin stops it after 2 seconds, as it does a search.",
        Work::Action | Work::Event => {
            "Do less in one call: Dupin stops actions and event handlers at their deadline."
        }
        Work::Filter => {
            "Make the filter return sooner: it runs as the user types, and Dupin shows the source's own matches once it overruns."
        }
    };
    Diagnostic::new(
        "deadline",
        format!("{} didn't finish before its deadline", work.doing()),
    )
    .file(entry)
    .hint(hint)
}
