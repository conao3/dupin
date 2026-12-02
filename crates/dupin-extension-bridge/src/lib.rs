mod call;
mod held;
pub mod services;
pub mod storage;
mod watch;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

pub use dupin_broker::{
    AppsAccess, AudioAccess, Base, BluetoothAccess, Broker, BrokerError, Capabilities, ClipboardAccess,
    ConsentReason, ConsentState, ContactsAccess, Denial, FilesKind, Generation, GrantSource, Local,
    LocalStore, MemoryLocal, OsAccess, OsConsumer, OsPermission, PackageId, Permit, Reconciliation,
    RemindersAccess, Request, Revision, SaveError, Scope, ScopeKey, StorageOp, StoreError, Trigger,
    WindowsAccess,
};
pub use dupin_extension_host::HostRequest;
use dupin_extension_host::Services as HostServices;
use dupin_host_services::files;
pub use services::{Failure, Services};
pub use storage::{Origin, PackageStorage};

const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
const MAX_PENDING: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentRequest {
    pub package: PackageId,
    pub revision: Revision,
    pub scope: Scope,
    pub reason: ConsentReason,
    pub description: String,
    pub permission: Option<OsPermission>,
}

impl ConsentRequest {
    pub fn key(&self) -> ScopeKey {
        self.scope.key()
    }

    pub fn needs_pick(&self) -> bool {
        self.scope.needs_pick()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageRef<'a> {
    Blob(&'a str),
    File { path: &'a str, handle: &'a str },
}

#[derive(Clone, Copy, Debug)]
pub enum ImageData<'a> {
    Bytes(&'a [u8]),
    File(&'a Path),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeEntry {
    pub scope: Scope,
    pub state: ConsentState,
    pub description: String,
    pub permission: Option<OsPermission>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    ConsentNeeded(PackageId),
    Changed(PackageId),
}

type Listener = Arc<dyn Fn(Notice) + Send + Sync>;

pub struct Session {
    bridge: Arc<Inner>,
    package: PackageId,
    revision: Revision,
    generation: Generation,
    trigger: Trigger,
    namespace: String,
    links: Mutex<HashSet<String>>,
    refused: Arc<Mutex<HashSet<OsPermission>>>,
}

impl Session {
    fn hold(&self, url: String) -> String {
        let link = self
            .bridge
            .held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .hold(&self.package, self.generation, url);
        self.links
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(link.clone());
        link
    }

    fn issue_links<'a>(&self, links: impl IntoIterator<Item = &'a str>) {
        self.links
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend(links.into_iter().map(str::to_owned));
    }
}

impl HostServices for Session {
    fn opens(&self, url: &str) -> bool {
        self.links
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(url)
    }

    fn call(
        &self,
        request: HostRequest,
        op: &str,
        args: &[u8],
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Vec<u8> {
        let asker = Asker {
            request: Some(request),
            ended: cancelled,
        };
        let reply = match self.dispatch(op, args, deadline, asker) {
            Ok(value) => serde_json::json!({ "ok": value }),
            Err(failure) => serde_json::json!({ "error": failure }),
        };
        let bytes = reply.to_string().into_bytes();
        if bytes.len() <= MAX_REPLY_BYTES {
            return bytes;
        }
        let failure = Failure::new(
            "too-large",
            format!("the result is larger than {} MiB", MAX_REPLY_BYTES / 1024 / 1024),
        );
        serde_json::json!({ "error": failure }).to_string().into_bytes()
    }

    fn ended(&self, run: u64, answered: &[u32]) {
        self.bridge.end_run(run, answered);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Asker<'a> {
    request: Option<HostRequest>,
    ended: &'a AtomicBool,
}

impl Asker<'_> {
    fn has_ended(&self, _locked: &State) -> bool {
        self.ended.load(Ordering::Relaxed)
    }
}

impl Asker<'static> {
    fn dupin() -> Self {
        static NEVER: AtomicBool = AtomicBool::new(false);
        Self {
            request: None,
            ended: &NEVER,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Ask {
    Consent(ScopeKey),
    TurnOn,
}

#[derive(Default)]
struct Askers {
    settled: bool,
    running: Vec<HostRequest>,
}

pub struct Call {
    pub services: Arc<dyn HostServices>,
    pub generation: Option<Generation>,
    refused: Arc<Mutex<HashSet<OsPermission>>>,
}

impl Call {
    pub fn none() -> Self {
        Self {
            services: Arc::new(dupin_extension_host::NoServices),
            generation: None,
            refused: Arc::default(),
        }
    }

    pub fn met_refusal(&self) -> bool {
        !self
            .refused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty()
    }
}

#[derive(Clone)]
pub struct Bridge {
    inner: Arc<Inner>,
}

struct Inner {
    state: Mutex<State>,
    services: Services,
    base: Option<PathBuf>,
    local: Mutex<Option<Box<dyn LocalStore>>>,
    read: AtomicBool,
    files: Mutex<HashMap<PackageId, FilesTable>>,
    shown_roots: Mutex<HashMap<PathBuf, String>>,
    home: Mutex<Option<PathBuf>>,
    watches: watch::Watches,
    clips: Mutex<HashMap<PackageId, watch::Staged>>,
    held: Mutex<held::Held>,
    listener: Mutex<Option<Listener>>,
}

type FilesTable = Arc<Mutex<Option<(Generation, files::Files)>>>;

struct State {
    broker: Broker,
    pending: Vec<ConsentRequest>,
    asked_while_off: HashSet<PackageId>,
    askers: HashMap<(PackageId, Ask), Askers>,
    os: HashMap<OsPermission, OsAccess>,
    os_refused: HashSet<(PackageId, OsPermission)>,
    problems: Vec<String>,
    seen: Option<Stamp>,
    origins: HashMap<PackageId, Origin>,
}

const LOCAL: &str = "your extension grants";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: metadata.modified().ok(),
        len: metadata.len(),
        inode: metadata.ino(),
    })
}

fn stamped_read(path: &Path) -> (Option<Stamp>, Base) {
    let stamp = stamp(path);
    (stamp, Base::read(path))
}

impl Bridge {
    pub fn new(broker: Broker, local: Option<Box<dyn LocalStore>>, services: Services) -> Self {
        Self::over(broker, None, local, true, services)
    }

    fn over(
        broker: Broker,
        base: Option<PathBuf>,
        local: Option<Box<dyn LocalStore>>,
        read: bool,
        services: Services,
    ) -> Self {
        let seen = base.as_deref().and_then(stamp);
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    broker,
                    pending: Vec::new(),
                    asked_while_off: HashSet::new(),
                    askers: HashMap::new(),
                    os: HashMap::new(),
                    os_refused: HashSet::new(),
                    problems: Vec::new(),
                    seen,
                    origins: HashMap::new(),
                }),
                services,
                base,
                local: Mutex::new(local),
                read: AtomicBool::new(read),
                files: Mutex::default(),
                shown_roots: Mutex::default(),
                home: Mutex::new(std::env::home_dir()),
                watches: watch::Watches::default(),
                clips: Mutex::default(),
                held: Mutex::default(),
                listener: Mutex::default(),
            }),
        }
    }

    pub fn open(base: &Path, local: Box<dyn LocalStore>, services: Services) -> Self {
        let (seen, base_grants) = stamped_read(base);
        let problems: Vec<_> = base_grants
            .problems()
            .into_iter()
            .map(|problem| format!("{}: {problem}", base.display()))
            .collect();
        let bridge = Self::over(
            Broker::new(base_grants, Local::unreadable()),
            Some(base.to_owned()),
            Some(local),
            false,
            services,
        );
        let mut state = bridge.inner.lock();
        state.problems = problems;
        state.seen = seen;
        drop(state);
        bridge
    }

    pub fn open_grants(&self) {
        let changed = self.inner.read_grants();
        self.inner.announce(changed);
    }

    fn grants_if_read(&self) -> Option<MutexGuard<'_, Option<Box<dyn LocalStore>>>> {
        self.grants_read().then(|| self.inner.grants())
    }

    pub fn grants_read(&self) -> bool {
        self.inner.read.load(Ordering::Acquire)
    }

    pub fn reload(&self) {
        self.inner.sync();
    }

    pub fn set_listener(&self, listener: impl Fn(Notice) + Send + Sync + 'static) {
        *self
            .inner
            .listener
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(listener));
    }

    pub fn set_bundled(&self, id: &PackageId, revision: Revision, on: bool) {
        self.inner.lock().broker.set_bundled(id.clone(), revision, on);
    }

    pub fn install(&self, id: &PackageId, revision: Revision, capabilities: Capabilities) -> Reconciliation {
        self.load(id, revision, capabilities, Origin::User)
    }

    pub fn install_bundled(
        &self,
        id: &PackageId,
        revision: Revision,
        capabilities: Capabilities,
    ) -> Reconciliation {
        self.load(id, revision, capabilities, Origin::Bundled)
    }

    fn load(
        &self,
        id: &PackageId,
        revision: Revision,
        capabilities: Capabilities,
        origin: Origin,
    ) -> Reconciliation {
        let mut grants = self.grants_if_read();
        let mut state = self.inner.lock();
        let synced = self.inner.sync_locked(&mut state);
        state.origins.insert(id.clone(), origin);
        let before = state.broker.generation(id);
        let decisions = state.broker.decisions();
        let report = state.broker.install(id.clone(), revision, capabilities);
        let changed = before != state.broker.generation(id);
        if changed {
            state.pending.retain(|request| request.package != *id);
            state.os_refused.retain(|(package, _)| package != id);
        }
        if !report.dropped.is_empty() || !report.changed.is_empty() || !report.kept.is_empty() {
            save(
                grants.as_mut().and_then(|grants| grants.as_deref_mut()),
                &mut state,
                &decisions,
            );
        }
        drop(state);
        drop(grants);
        if changed {
            self.inner.forget_files(id);
            self.inner.notify(Notice::Changed(id.clone()));
        }
        self.inner.announce(synced);
        report
    }

    pub fn call(&self, id: &PackageId, trigger: Trigger) -> Call {
        match self.session(id, trigger) {
            Some(session) => Call {
                generation: Some(session.generation),
                refused: session.refused.clone(),
                services: Arc::new(session),
            },
            None => Call::none(),
        }
    }

    fn session(&self, id: &PackageId, trigger: Trigger) -> Option<Session> {
        self.inner.session(id, trigger)
    }

    pub fn authorize(&self, id: &PackageId, request: &Request, trigger: Trigger) -> Result<Permit, Failure> {
        let session = self
            .session(id, trigger)
            .ok_or_else(|| failure_for(&Denial::NotInstalled))?;
        session.permit(request, Asker::dupin())
    }

    pub fn read_image<R>(
        &self,
        id: &PackageId,
        image: &ImageRef<'_>,
        read: impl FnOnce(ImageData<'_>) -> R,
    ) -> Result<R, Failure> {
        self.session(id, Trigger::Query)
            .ok_or_else(|| failure_for(&Denial::NotInstalled))?
            .read_image(image, read)
    }

    pub fn open_held(&self, id: &PackageId, link: &str) -> Result<String, Failure> {
        self.inner.sync();
        let generation = {
            let state = self.inner.lock();
            state
                .broker
                .is_enabled(id)
                .then(|| state.broker.generation(id))
                .flatten()
        };
        let held = self
            .inner
            .held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        generation
            .and_then(|generation| held.resolve(id, generation, link))
            .map(str::to_owned)
            .ok_or_else(|| Failure::new("revoked", "that link is no longer available; search again"))
    }

    pub fn validate(&self, permit: &Permit) -> bool {
        self.inner.sync();
        self.inner.lock().broker.validate(permit)
    }

    pub fn is_current(&self, id: &PackageId, generation: Option<Generation>) -> bool {
        generation.is_none() || self.inner.lock().broker.generation(id) == generation
    }

    pub fn is_enabled(&self, id: &PackageId) -> bool {
        self.inner.lock().broker.is_enabled(id)
    }

    pub fn ships_off(&self, id: &PackageId) -> bool {
        self.inner.lock().broker.ships_off(id)
    }

    pub fn is_turned_off(&self, id: &PackageId) -> bool {
        self.inner.lock().broker.is_turned_off(id)
    }

    pub fn set_enabled(&self, id: &PackageId, enabled: bool) -> Result<(), SaveError> {
        self.change(id, |broker| broker.set_enabled(id, enabled))?;
        self.inner.lock().asked_while_off.remove(id);
        Ok(())
    }

    pub fn asked_while_off(&self, id: &PackageId) -> bool {
        self.inner.lock().asked_while_off.contains(id)
    }

    pub fn show_root_as(&self, binding: PathBuf, shown: String) {
        self.inner
            .shown_roots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(binding, shown);
    }

    pub fn set_home(&self, home: Option<PathBuf>) {
        *self
            .inner
            .home
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = home;
    }

    pub fn allow(
        &self,
        id: &PackageId,
        revision: &Revision,
        scope: &Scope,
        binding: Option<PathBuf>,
    ) -> Result<(), SaveError> {
        let key = scope.key();
        let binding = binding.or_else(|| Some(scope.declared_path()?.resolve(self.inner.home().as_deref()?)));
        self.change(id, |broker| {
            broker.consent(id, revision, scope, binding)?;
            if !broker.is_enabled(id) {
                broker.set_enabled(id, true)?;
            }
            Ok(())
        })?;
        let mut state = self.inner.lock();
        state.asked_while_off.remove(id);
        state
            .pending
            .retain(|request| request.package != *id || request.key() != key);
        Ok(())
    }

    pub fn revoke(&self, id: &PackageId, key: &ScopeKey) -> Result<(), SaveError> {
        self.change(id, |broker| broker.revoke(id, key))?;
        self.inner
            .lock()
            .pending
            .retain(|request| request.package != *id || request.key() != *key);
        Ok(())
    }

    pub fn forget_grants(&self, id: &PackageId) -> Result<(), SaveError> {
        self.change(id, |broker| broker.forget(id))?;
        let mut state = self.inner.lock();
        state.asked_while_off.remove(id);
        state.os_refused.retain(|(package, _)| package != id);
        state.pending.retain(|request| request.package != *id);
        Ok(())
    }

    pub fn origin(&self, id: &PackageId) -> Origin {
        self.inner.lock().origins.get(id).copied().unwrap_or_default()
    }

    pub fn delete_data(&self, id: &PackageId, origin: Origin) -> Result<(), Failure> {
        self.inner
            .services
            .storage
            .discard(&storage::namespace(id, origin))
    }

    pub fn set_os_access(&self, permission: OsPermission, access: OsAccess) {
        let changed: Vec<_> = {
            let mut state = self.inner.lock();
            let previous = state
                .os
                .get(&permission)
                .copied()
                .unwrap_or(OsAccess::NotDetermined);
            let answered = access != OsAccess::NotDetermined && access != previous;
            let before: Vec<_> = state
                .broker
                .os_consumers()
                .into_iter()
                .filter(|consumer| consumer.permission == permission)
                .map(|consumer| {
                    (
                        consumer.package.clone(),
                        state.broker.generation(&consumer.package),
                    )
                })
                .collect();
            state.broker.set_os_access(permission, access);
            state.os.insert(permission, access);
            if access != previous {
                state.os_refused.retain(|(_, refused)| *refused != permission);
            }
            if answered {
                state
                    .pending
                    .retain(|request| request.reason != ConsentReason::OsAccess(permission));
            }
            let mut changed: Vec<_> = before
                .into_iter()
                .filter(|(id, generation)| access != previous || state.broker.generation(id) != *generation)
                .map(|(id, _)| id)
                .collect();
            changed.dedup();
            changed
        };
        for id in changed {
            self.inner.forget_files(&id);
            self.inner.notify(Notice::Changed(id));
        }
        self.inner.refresh_watches();
    }

    pub fn os_access(&self, permission: OsPermission) -> OsAccess {
        self.inner
            .lock()
            .os
            .get(&permission)
            .copied()
            .unwrap_or(OsAccess::NotDetermined)
    }

    pub fn os_refused(&self, id: &PackageId) -> Vec<OsPermission> {
        let mut refused: Vec<_> = self
            .inner
            .lock()
            .os_refused
            .iter()
            .filter(|(package, _)| package == id)
            .map(|(_, permission)| *permission)
            .collect();
        refused.sort();
        refused
    }

    pub fn pending(&self, id: Option<&PackageId>) -> Vec<ConsentRequest> {
        self.inner
            .lock()
            .pending
            .iter()
            .filter(|request| id.is_none_or(|id| request.package == *id))
            .cloned()
            .collect()
    }

    pub fn scopes(&self, id: &PackageId) -> Vec<ScopeEntry> {
        self.inner
            .lock()
            .broker
            .consents(id)
            .into_iter()
            .map(|(scope, state)| ScopeEntry {
                description: scope.to_string(),
                permission: scope.os_permission(),
                scope,
                state,
            })
            .collect()
    }

    pub fn revision(&self, id: &PackageId) -> Option<Revision> {
        self.inner.lock().broker.revision(id).cloned()
    }

    pub fn os_consumers(&self) -> Vec<OsConsumer> {
        self.inner.lock().broker.os_consumers()
    }

    pub fn problems(&self) -> Vec<String> {
        self.inner.lock().problems.clone()
    }

    pub fn watch_clipboard(
        &self,
        id: &PackageId,
        deliver: impl Fn(serde_json::Value) + Send + Sync + 'static,
    ) {
        self.inner.watches.register(id.clone(), Arc::new(deliver));
        self.inner.refresh_watches();
    }

    pub fn unwatch_clipboard(&self, id: &PackageId) {
        self.inner.watches.unregister(id);
        self.inner
            .clips
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(id);
    }

    fn change(
        &self,
        id: &PackageId,
        change: impl FnOnce(&mut Broker) -> Result<(), BrokerError>,
    ) -> Result<(), SaveError> {
        if !self.grants_read() {
            return Err(SaveError::Refused(BrokerError::GrantsUnreadable));
        }
        let mut grants = self.inner.grants();
        let mut state = self.inner.lock();
        let synced = self.inner.sync_locked(&mut state);
        let before = state.broker.generation(id);
        let changed = match grants.as_deref_mut() {
            Some(store) => state.broker.change_saved(store, change),
            None => change(&mut state.broker).map_err(SaveError::Refused),
        };
        drop(grants);
        if let Err(error) = changed {
            drop(state);
            self.inner.announce(synced);
            return Err(error);
        }
        let bumped = state.broker.generation(id) != before;
        drop(state);
        if bumped {
            self.inner.forget_files(id);
        }
        self.inner.notify(Notice::Changed(id.clone()));
        self.inner.announce(synced);
        self.inner.refresh_watches();
        Ok(())
    }
}

impl Inner {
    fn home(&self) -> Option<PathBuf> {
        self.home
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn grants(&self) -> MutexGuard<'_, Option<Box<dyn LocalStore>>> {
        self.local.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn session(self: &Arc<Self>, id: &PackageId, trigger: Trigger) -> Option<Session> {
        self.sync();
        let state = self.lock();
        let (Some(revision), Some(generation)) = (state.broker.revision(id), state.broker.generation(id))
        else {
            return None;
        };
        Some(Session {
            bridge: self.clone(),
            package: id.clone(),
            revision: revision.clone(),
            generation,
            trigger,
            namespace: storage::namespace(id, state.origins.get(id).copied().unwrap_or_default()),
            links: Mutex::default(),
            refused: Arc::default(),
        })
    }

    fn notify(&self, notice: Notice) {
        let listener = self
            .listener
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(listener) = listener {
            listener(notice);
        }
    }

    fn read_grants(&self) -> Vec<PackageId> {
        if self.read.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut grants = self.grants();
        let Some(store) = grants
            .as_deref_mut()
            .filter(|_| !self.read.load(Ordering::Acquire))
        else {
            return Vec::new();
        };
        let loaded = Local::load(store);
        let mut state = self.lock();
        let problem = loaded.as_ref().err().map(ToString::to_string);
        note_problem(&mut state, LOCAL, &problem);
        let Ok(loaded) = loaded else {
            return Vec::new();
        };
        let changed = state.broker.replace_local(loaded.clone());
        save(Some(store), &mut state, &loaded);
        self.read.store(true, Ordering::Release);
        state
            .pending
            .retain(|request| !changed.contains(&request.package));
        changed
    }

    fn sync(self: &Arc<Self>) {
        let changed = {
            let mut state = self.lock();
            self.sync_locked(&mut state)
        };
        self.announce(changed);
    }

    fn sync_locked(&self, state: &mut State) -> Vec<PackageId> {
        let mut changed = Vec::new();
        if let Some(path) = &self.base
            && let now = stamp(path)
            && now != state.seen
        {
            state.seen = now;
            let base = Base::read(path);
            note_problem(state, &path.display().to_string(), &base.problems());
            changed.extend(state.broker.replace_base(base));
        }
        changed.sort();
        changed.dedup();
        state
            .pending
            .retain(|request| !changed.contains(&request.package));
        changed
    }

    fn announce(self: &Arc<Self>, changed: Vec<PackageId>) {
        if changed.is_empty() {
            return;
        }
        for id in changed {
            self.forget_files(&id);
            self.notify(Notice::Changed(id));
        }
        self.refresh_watches();
    }

    fn files(&self, id: &PackageId) -> FilesTable {
        self.files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(id.clone())
            .or_default()
            .clone()
    }

    fn forget_files(&self, id: &PackageId) {
        self.files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(id);
    }

    fn needs_consent(
        &self,
        state: &mut State,
        id: &PackageId,
        needed: dupin_broker::ConsentNeeded,
        by: Option<HostRequest>,
    ) -> Failure {
        let request = ConsentRequest {
            package: id.clone(),
            revision: needed.revision,
            description: needed.scope.to_string(),
            permission: match needed.reason {
                ConsentReason::OsAccess(permission) => Some(permission),
                _ => needed.scope.os_permission(),
            },
            reason: needed.reason,
            scope: needed.scope,
        };
        let key = request.key();
        let mut failure = Failure::new(
            "needs-consent",
            match request.reason {
                ConsentReason::OsAccess(permission) => format!(
                    "Dupin needs macOS {} access before the extension can {}.",
                    permission.name(),
                    request.description
                ),
                ConsentReason::Changed => format!(
                    "The extension changed what it asks for; allow it to {} again.",
                    request.description
                ),
                ConsentReason::NotGranted => format!("Allow the extension to {} first.", request.description),
            },
        )
        .scope(key.to_string());
        failure.description = Some(request.description.clone());
        failure.permission = request.permission.map(|permission| permission.name().into());
        let before = state.pending.len();
        state
            .pending
            .retain(|pending| pending.package != *id || pending.key() != key);
        let up = state.pending.len() < before;
        state.pending.insert(0, request);
        state.pending.truncate(MAX_PENDING);
        state.asked(id, Ask::Consent(key), up, by);
        failure
    }

    fn end_run(&self, run: u64, answered: &[u32]) {
        let mut withdrawn = Vec::new();
        {
            let mut state = self.lock();
            withdrawn.extend(
                state
                    .askers
                    .extract_if(|_, askers| {
                        askers.running.retain(|request| {
                            if request.run != run {
                                return true;
                            }
                            askers.settled |= answered.contains(&request.call);
                            false
                        });
                        askers.running.is_empty()
                    })
                    .filter(|(_, askers)| !askers.settled)
                    .map(|(question, _)| question),
            );
            for (id, ask) in &withdrawn {
                match ask {
                    Ask::Consent(key) => state
                        .pending
                        .retain(|pending| pending.package != *id || pending.key() != *key),
                    Ask::TurnOn => {
                        state.asked_while_off.remove(id);
                    }
                }
            }
        }
        let mut packages: Vec<_> = withdrawn.into_iter().map(|(id, _)| id).collect();
        packages.sort();
        packages.dedup();
        for id in packages {
            self.notify(Notice::ConsentNeeded(id));
        }
    }
}

impl State {
    fn asked(&mut self, id: &PackageId, ask: Ask, up: bool, by: Option<HostRequest>) {
        let question = (id.clone(), ask);
        match (by, self.askers.get_mut(&question)) {
            (None, Some(askers)) => askers.settled = true,
            (None, None) => {}
            (Some(request), Some(askers)) => {
                askers.settled &= up;
                askers.running.push(request);
            }
            (Some(request), None) => {
                self.askers.insert(
                    question,
                    Askers {
                        settled: up,
                        running: vec![request],
                    },
                );
            }
        }
    }
}

fn save(store: Option<&mut (dyn LocalStore + 'static)>, state: &mut State, before: &Local) {
    let Some(store) = store else {
        return;
    };
    if let Err(error) = state.broker.save(store, before) {
        let problem = format!("{LOCAL}: {error}");
        if !state.problems.contains(&problem) {
            state.problems.push(problem);
        }
    }
}

fn note_problem<'a>(state: &mut State, source: &str, problems: impl IntoIterator<Item = &'a String>) {
    let prefix = format!("{source}: ");

    state.problems.retain(|known| !known.starts_with(&prefix));
    for problem in problems {
        state.problems.push(format!("{prefix}{problem}"));
    }
}

pub(crate) fn failure_for(denial: &Denial) -> Failure {
    let code = match denial {
        Denial::NotInstalled => "not-installed",
        Denial::StaleRevision => "stale",
        Denial::GrantsUnreadable => "unavailable",
        Denial::Disabled => "disabled",
        Denial::Invalid(_) => "invalid",
        Denial::Undeclared(_) => "undeclared",
        Denial::OutOfScope { .. } => "out-of-scope",
        Denial::NeedsActivation => "needs-activation",
        Denial::Revoked(_) => "revoked",
        Denial::DeniedByBase(_) => "denied",
        Denial::OsDenied(_) | Denial::OsRestricted(_) => "os-denied",
    };
    let failure = Failure::new(code, denial.to_string());
    match denial {
        Denial::Undeclared(key)
        | Denial::OutOfScope { key, .. }
        | Denial::Revoked(key)
        | Denial::DeniedByBase(key) => failure.scope(key.to_string()),
        Denial::OsDenied(permission) | Denial::OsRestricted(permission) => Failure {
            permission: Some(permission.name().into()),
            ..failure
        },
        _ => failure,
    }
}

pub fn exec_inputs(scope: &Scope) -> Vec<String> {
    match scope {
        Scope::Exec { args, .. } => args.iter().filter_map(|arg| call::placeholder(arg)).collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
