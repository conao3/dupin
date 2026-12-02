use std::collections::BTreeMap;
use std::mem::DropGuard;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use dupin_ext_sdk::fixture::{self, Consent, FilesReply, Replies};
use dupin_extension_bridge::services::{self, Services, Subscription};
use dupin_extension_bridge::storage::Namespace;
use dupin_extension_bridge::{
    Base, Bridge, Broker, Failure, FilesKind, Local, OsAccess, OsPermission, PackageId, PackageStorage,
    Revision, Scope,
};
use dupin_extension_http as http;
use dupin_host_services::{
    Authority, apps, audio, bluetooth, calendar, contacts, context, exec, reminders, windows,
};
use dupin_js_runtime::Diagnostic;
use dupin_storage::{Limits, MemoryKey, NewRecord, Store};
use serde_json::Value;

use super::super::Extension;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const STORAGE_DIR: &str = ".storage";
const FIXTURE_HOME: &str = "/Users/dupin";
const UNRUN_PROGRAM: &str = "/usr/bin/false";

#[derive(Default)]
pub(super) struct Effects {
    pub clipboard: Vec<String>,
    pub windows: Vec<windows::Frame>,
    pub storage: Option<Value>,
}

pub(super) struct Fixture {
    pub bridge: Bridge,
    replier: Replier,
}

struct FixtureClock(i64);

impl dupin_storage::Clock for FixtureClock {
    fn now(&self) -> std::time::SystemTime {
        std::time::UNIX_EPOCH + std::time::Duration::from_millis(self.0.max(0) as u64)
    }
}

struct Replier {
    state: Arc<State>,
    scratch: tempfile::TempDir,
}

struct State {
    replies: Replies,
    now: i64,
    storage: PackageStorage,
    opened: Mutex<Option<Arc<Namespace>>>,
    stored: Mutex<Vec<Value>>,
    effects: Mutex<Effects>,
    windows: Option<windows::Service<windows::Fixture>>,
    context: Option<context::Service<context::Fixture>>,
    apps: Option<apps::Service<apps::Fixture>>,
    audio: Option<audio::Service<audio::Fixture>>,
    contacts: Option<contacts::Service<contacts::Fixture>>,
    bluetooth: Option<bluetooth::Service<bluetooth::Fixture>>,
    reminders: Option<reminders::Service<reminders::Fixture>>,
    snippets: Mutex<Snippets>,
    watchers: Mutex<Vec<(u64, Watcher)>>,
    subscriptions: AtomicU64,
}

type Watcher = Arc<dyn Fn(Value) + Send + Sync>;

impl Fixture {
    pub fn open(
        extension: &Extension,
        name: &str,
        replies: &Replies,
        preferences: &serde_json::Map<String, Value>,
        now: i64,
    ) -> Result<Self, Diagnostic> {
        let replier = Replier::new(replies, preferences, now)?;
        let bridge = Bridge::new(
            Broker::new(Base::default(), Local::default()),
            None,
            replier.services(),
        );
        bridge.set_home(Some(replier.scratch.path().join("home")));
        bridge.install(
            &extension.package,
            extension.revision.clone(),
            extension.capabilities.clone(),
        );
        replier.grant(&bridge, &extension.package, &extension.revision, name)?;
        Ok(Self { bridge, replier })
    }

    pub fn take_effects(&self) -> Effects {
        self.replier.take_effects()
    }

    pub fn take_snippets(&self) -> Option<serde_json::Map<String, Value>> {
        self.replier.take_snippets()
    }
}

#[derive(Default)]
struct Snippets {
    declared: BTreeMap<String, dupin_core::config::Snippet>,
    stored: Vec<dupin_core::snippets::Snippet>,
    paste: bool,
    changed: bool,
}

impl Snippets {
    fn seeded(preferences: &serde_json::Map<String, Value>) -> Self {
        let mut snippets = Self {
            paste: preferences
                .get("paste")
                .and_then(Value::as_bool)
                .unwrap_or_default(),
            ..Self::default()
        };
        let listed = preferences.get("snippets").and_then(Value::as_array);
        for entry in listed.into_iter().flatten() {
            let Ok(snippet) = serde_json::from_value::<dupin_core::snippets::Snippet>(entry.clone()) else {
                continue;
            };
            if entry.get("source").and_then(Value::as_str) == Some("config") {
                snippets.declared.insert(
                    snippet.keyword,
                    dupin_core::config::Snippet {
                        name: snippet.name,
                        text: snippet.text,
                    },
                );
            } else {
                snippets.stored.push(snippet);
            }
        }
        snippets
    }
}

impl Replier {
    fn new(
        replies: &Replies,
        preferences: &serde_json::Map<String, Value>,
        now: i64,
    ) -> Result<Self, Diagnostic> {
        let scratch = tempfile::Builder::new()
            .prefix("dupin-fixture-")
            .tempdir()
            .map_err(|error| {
                Diagnostic::new(
                    "fixtures-unreadable",
                    format!("couldn't make a scratch folder: {error}"),
                )
            })?;
        let key = dupin_storage::DataKey::from_slice(&[0x5a; 32]).expect("32 bytes make a key");
        let storage = dupin_storage::Storage::new(scratch.path().join(STORAGE_DIR), MemoryKey::new(key))
            .with_clock(FixtureClock(now));
        let windows = replies.windows.as_ref().map(window_fixture).transpose()?;
        let context = replies.context.as_ref().map(context_fixture).transpose()?;
        let apps = replies.apps.as_ref().map(apps_fixture).transpose()?;
        let audio = replies.audio.as_ref().map(audio_fixture).transpose()?;
        let contacts = replies.contacts.as_ref().map(contacts_fixture).transpose()?;
        let bluetooth = replies.bluetooth.as_ref().map(bluetooth_fixture).transpose()?;
        let reminders = replies
            .reminders
            .as_ref()
            .map(|reply| reminders_fixture(reply, now))
            .transpose()?;
        let state = Arc::new(State {
            replies: replies.clone(),
            now,
            storage: PackageStorage::new(storage),
            opened: Mutex::default(),
            stored: Mutex::new(replies.storage.clone()),
            effects: Mutex::default(),
            windows,
            context,
            apps,
            audio,
            contacts,
            bluetooth,
            reminders,
            snippets: Mutex::new(Snippets::seeded(preferences)),
            watchers: Mutex::default(),
            subscriptions: AtomicU64::default(),
        });
        Ok(Self { state, scratch })
    }

    fn services(&self) -> Services {
        let shared = || Box::new(Shared(self.state.clone()));
        Services {
            http: shared(),
            exec: shared(),
            storage: shared(),
            clipboard: shared(),
            dictionary: shared(),
            calculator: shared(),
            snippets: shared(),
            calendar: shared(),
            windows: shared(),
            context: shared(),
            apps: shared(),
            audio: shared(),
            contacts: shared(),
            bluetooth: shared(),
            reminders: shared(),
        }
    }

    fn grant(
        &self,
        bridge: &Bridge,
        id: &PackageId,
        revision: &Revision,
        name: &str,
    ) -> Result<(), Diagnostic> {
        let replies = &self.state.replies;
        let scratch = &self.scratch;
        let invalid = |message: String, field: &str| {
            Diagnostic::new("invalid-fixture", message)
                .file(name)
                .field(field.to_owned())
        };
        for permission in OsPermission::ALL {
            bridge.set_os_access(permission, OsAccess::Allowed);
        }
        let refused = |error: dupin_extension_bridge::SaveError| {
            Diagnostic::new(
                "invalid-fixture",
                format!("the broker refused the fixture's consent: {error}"),
            )
            .file(name)
        };
        bridge.set_enabled(id, true).map_err(refused)?;
        let scopes = bridge.scopes(id);
        let declared: Vec<String> = scopes.iter().map(|entry| entry.scope.key().to_string()).collect();
        if let Some(key) = replies.consent.keys().find(|key| !declared.contains(key)) {
            return Err(invalid(
                format!("the package doesn't declare {key}"),
                &format!("replies.consent.{key}"),
            )
            .hint(format!("Name a declared scope: {}.", declared.join(", "))));
        }
        let files_scopes: Vec<String> = scopes
            .iter()
            .filter_map(|entry| match &entry.scope {
                Scope::Files { name, .. } => Some(name.as_str().to_owned()),
                _ => None,
            })
            .collect();
        if let Some(scope) = replies.files.keys().find(|scope| !files_scopes.contains(scope)) {
            return Err(invalid(
                format!("the package declares no files scope {scope:?}"),
                &format!("replies.files.{scope}"),
            ));
        }
        for entry in scopes {
            let key = entry.scope.key();
            let consent = replies
                .consent
                .get(&key.to_string())
                .copied()
                .unwrap_or(Consent::Allow);
            if consent == Consent::Pending {
                continue;
            }
            let binding = match &entry.scope {
                Scope::Files { name, kind, path, .. } => {
                    let binding = materialize(
                        scratch.path(),
                        name.as_str(),
                        *kind,
                        replies.files.get(name.as_str()),
                    )
                    .map_err(|error| {
                        Diagnostic::new(
                            "fixtures-unreadable",
                            format!("couldn't write the fixture's files: {error}"),
                        )
                        .file(name.as_str().to_owned())
                    })?;
                    let shown = match path {
                        Some(path) => path.resolve(Path::new(FIXTURE_HOME)).display().to_string(),
                        None => format!("/fixture/{name}"),
                    };
                    bridge.show_root_as(binding.clone(), shown);
                    Some(binding)
                }
                scope if scope.needs_binding() => Some(PathBuf::from(UNRUN_PROGRAM)),
                _ => None,
            };
            bridge
                .allow(id, revision, &entry.scope, binding)
                .map_err(refused)?;
            if consent == Consent::Deny {
                bridge.revoke(id, &key).map_err(refused)?;
            }
        }
        Ok(())
    }

    fn take_snippets(&self) -> Option<serde_json::Map<String, Value>> {
        let mut snippets = lock(&self.state.snippets);
        std::mem::take(&mut snippets.changed).then(|| {
            dupin_core::snippets::preferences(&snippets.declared, &snippets.stored, snippets.paste).0
        })
    }

    fn take_effects(&self) -> Effects {
        let mut effects = std::mem::take(&mut *lock(&self.state.effects));
        if let Some(windows) = &self.state.windows {
            effects.windows = std::mem::take(&mut *lock(&windows.backend().moves));
        }
        let Some(namespace) = lock(&self.state.opened).clone() else {
            return effects;
        };
        let now = match namespace.with(records) {
            Ok(records) => records,
            Err(error) => vec![Value::from(format!("the store couldn't be read: {error}"))],
        };
        let mut stored = lock(&self.state.stored);
        if *stored != now {
            effects.storage = Some(Value::from(now.clone()));
            *stored = now;
        }
        effects
    }
}

pub(in crate::extensions) const HEADLESS_FIXTURE: &str = "DUPIN_HEADLESS_EXTENSION_FIXTURE";

#[derive(serde::Serialize, serde::Deserialize)]
pub(in crate::extensions) struct HeadlessFixture {
    pub fixture: PathBuf,
    pub name: String,
    pub revision: String,
    pub events: Vec<(usize, f64)>,
}

const PLACED_FIXTURE: &str = ".headless-fixture.json";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Placed {
    name: String,
    fixture: PathBuf,
}

fn placed() -> Option<HeadlessFixture> {
    let folder = super::super::directory()?;
    let placed: Placed = serde_json::from_str(&std::fs::read_to_string(folder.join(PLACED_FIXTURE)).ok()?)
        .inspect_err(|error| crate::log::warn(&format!("{PLACED_FIXTURE}: {error}")))
        .ok()?;
    let package = super::super::bundled::find(&super::super::bundled::directory()?, &placed.name)?;
    let (_, revision, _) = super::super::declaration_of(&package).ok()?;
    Some(HeadlessFixture {
        fixture: folder.join(placed.fixture),
        name: placed.name,
        revision: revision.as_str().to_owned(),
        events: Vec::new(),
    })
}

pub(in crate::extensions) struct Headless {
    name: String,
    revision: Revision,
    replier: Replier,
    granted: Mutex<bool>,
    preferences: Mutex<Arc<dupin_js_runtime::Preferences>>,
    events: Vec<(f64, Value)>,
    played: Mutex<usize>,
}

pub(in crate::extensions) fn headless() -> Option<&'static Headless> {
    static HEADLESS: OnceLock<Option<Headless>> = OnceLock::new();
    if !rune::tooling::is_headless() {
        return None;
    }
    HEADLESS
        .get_or_init(|| {
            let handed: HeadlessFixture = match std::env::var(HEADLESS_FIXTURE) {
                Ok(handed) => serde_json::from_str(&handed).ok()?,
                Err(_) => placed()?,
            };
            Headless::open(handed)
                .inspect_err(|diagnostic| crate::log::warn(&format!("render fixture: {diagnostic}")))
                .ok()
        })
        .as_ref()
}

impl Headless {
    pub fn open(handed: HeadlessFixture) -> Result<Self, Diagnostic> {
        let name = handed.fixture.display().to_string();
        let parsed = fixture::read(&name, &handed.fixture)?;
        let now = fixture::parse_time(&parsed.environment.now).expect("validated by `fixture::parse`");
        let revision =
            Revision::new(handed.revision).map_err(|error| Diagnostic::new("invalid-package", error))?;
        Ok(Self {
            name: handed.name,
            revision,
            replier: Replier::new(&parsed.replies, &parsed.preferences, now)?,
            granted: Mutex::default(),
            preferences: Mutex::new(Arc::new(parsed.preferences.clone())),
            events: handed
                .events
                .iter()
                .filter_map(|(index, at)| match parsed.steps.get(*index)?.action() {
                    fixture::Action::Event(CLIPBOARD_EVENT, data) => Some((*at, data.clone())),
                    _ => None,
                })
                .collect(),
            played: Mutex::default(),
        })
    }

    pub fn services(&self) -> Services {
        self.replier.services()
    }

    pub fn renders(&self, extension: &Extension) -> bool {
        extension.id == self.name && extension.revision == self.revision
    }

    pub fn grant(&self, bridge: &Bridge, extension: &Extension) {
        if !self.renders(extension) {
            return;
        }
        let mut granted = lock(&self.granted);
        if *granted {
            return;
        }
        match self
            .replier
            .grant(bridge, &extension.package, &extension.revision, &self.name)
        {
            Ok(()) => *granted = true,
            Err(diagnostic) => crate::log::warn(&format!("fixture for {}: {diagnostic}", self.name)),
        }
    }

    pub fn preferences(&self, extension: &Extension) -> Option<Arc<dupin_js_runtime::Preferences>> {
        if !self.renders(extension) {
            return None;
        }
        let mut held = lock(&self.preferences);
        if let Some(snippets) = self.replier.take_snippets() {
            let mut preferences = (**held).clone();
            preferences.extend(snippets);
            *held = Arc::new(preferences);
        }
        Some(held.clone())
    }

    pub fn play_events(&self, clock: f64) {
        let mut played = lock(&self.played);
        while let Some((at, copy)) = self.events.get(*played)
            && *at <= clock
        {
            *played += 1;
            let watchers: Vec<Watcher> = lock(&self.replier.state.watchers)
                .iter()
                .map(|(_, watcher)| watcher.clone())
                .collect();
            for watcher in watchers {
                watcher(copy.clone());
            }
        }
    }
}

pub(in crate::extensions) const CLIPBOARD_EVENT: &str = "clipboard";

fn window_fixture(reply: &fixture::WindowsReply) -> Result<windows::Service<windows::Fixture>, Diagnostic> {
    let invalid = |field: String, error: serde_json::Error| {
        Diagnostic::new("invalid-fixture", error.to_string()).field(field)
    };
    let displays = reply
        .displays
        .iter()
        .enumerate()
        .map(|(index, display)| {
            serde_json::from_value(display.clone())
                .map_err(|error| invalid(format!("replies.windows.displays[{index}]"), error))
        })
        .collect::<Result<_, _>>()?;
    let focused = serde_json::from_value(reply.focused.clone())
        .map_err(|error| invalid("replies.windows.focused".into(), error))?;
    Ok(windows::Service::new(windows::Fixture::new(displays, focused)))
}

fn context_fixture(reply: &fixture::ContextReply) -> Result<context::Service<context::Fixture>, Diagnostic> {
    let invalid = |field: &str, error: serde_json::Error| {
        Diagnostic::new("invalid-fixture", error.to_string()).field(format!("replies.context.{field}"))
    };
    Ok(context::Service::new(context::Fixture {
        frontmost: serde_json::from_value(reply.frontmost.clone())
            .map_err(|error| invalid("frontmost", error))?,
        document: serde_json::from_value(reply.document.clone())
            .map_err(|error| invalid("document", error))?,
    }))
}

fn apps_fixture(reply: &fixture::AppsReply) -> Result<apps::Service<apps::Fixture>, Diagnostic> {
    let running = serde_json::from_value(reply.running.clone()).map_err(|error| {
        Diagnostic::new("invalid-fixture", error.to_string()).field("replies.apps.running")
    })?;
    Ok(apps::Service::new(apps::Fixture::new(
        running,
        reply.refuse.clone(),
    )))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AudioReply {
    #[serde(default)]
    outputs: Vec<audio::Device>,
    #[serde(default)]
    inputs: Vec<audio::Device>,
    volume_steps: Option<u32>,
}

fn audio_fixture(reply: &Value) -> Result<audio::Service<audio::Fixture>, Diagnostic> {
    let AudioReply {
        outputs,
        inputs,
        volume_steps,
    } = serde_json::from_value(reply.clone())
        .map_err(|error| Diagnostic::new("invalid-fixture", error.to_string()).field("replies.audio"))?;
    let fixture = audio::Fixture::new(audio::Devices { outputs, inputs });
    Ok(audio::Service::new(match volume_steps {
        Some(steps) => fixture.with_volume_steps(steps),
        None => fixture,
    }))
}

fn reminders_fixture(
    reply: &[Value],
    now: i64,
) -> Result<reminders::Service<reminders::Fixture>, Diagnostic> {
    let listed = serde_json::from_value(Value::from(reply.to_vec()))
        .map_err(|error| Diagnostic::new("invalid-fixture", error.to_string()).field("replies.reminders"))?;
    Ok(reminders::Service::new(reminders::Fixture::new(
        OsAccess::Allowed,
        now,
        listed,
    )))
}

fn contacts_fixture(reply: &Value) -> Result<contacts::Service<contacts::Fixture>, Diagnostic> {
    let cards = serde_json::from_value(reply.clone())
        .map_err(|error| Diagnostic::new("invalid-fixture", error.to_string()).field("replies.contacts"))?;
    Ok(contacts::Service::new(contacts::Fixture {
        access: OsAccess::Allowed,
        cards,
    }))
}

fn bluetooth_fixture(
    reply: &fixture::BluetoothReply,
) -> Result<bluetooth::Service<bluetooth::Fixture>, Diagnostic> {
    let devices = serde_json::from_value(reply.devices.clone()).map_err(|error| {
        Diagnostic::new("invalid-fixture", error.to_string()).field("replies.bluetooth.devices")
    })?;
    let refuse = reply
        .refuse
        .iter()
        .enumerate()
        .map(|(index, address)| {
            bluetooth::Address::parse(address).map_err(|error| {
                Diagnostic::new("invalid-fixture", error.to_string())
                    .field(format!("replies.bluetooth.refuse[{index}]"))
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(bluetooth::Service::new(bluetooth::Fixture::new(devices, refuse)))
}

fn records(store: &Store) -> Result<Vec<Value>, dupin_storage::Error> {
    let mut records = Vec::new();
    let mut before = None;
    loop {
        let page = store.list(before.as_ref(), usize::MAX)?;
        records.extend(page.records.into_iter().map(|record| record.data));
        match page.next {
            Some(next) => before = Some(next),
            None => break,
        }
    }
    records.reverse();
    Ok(records)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn materialize(
    root: &Path,
    scope: &str,
    kind: FilesKind,
    reply: Option<&FilesReply>,
) -> std::io::Result<PathBuf> {
    let path = root.join(scope);
    match (kind, reply) {
        (FilesKind::File, reply) => {
            let text = match reply {
                Some(FilesReply::File(text)) => text.as_str(),
                _ => "",
            };
            std::fs::write(&path, text)?;
        }
        (FilesKind::Directory, reply) => {
            std::fs::create_dir_all(&path)?;
            if let Some(FilesReply::Directory(files)) = reply {
                for (relative, text) in files {
                    let file = path.join(relative);
                    if let Some(parent) = file.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(file, text)?;
                }
            }
        }
    }
    Ok(path)
}

struct Shared(Arc<State>);

fn missing(what: String) -> Failure {
    Failure::new("unavailable", format!("the fixture has no reply for {what}"))
}

impl services::Http for Shared {
    fn fetch(
        &self,
        request: http::Request,
        _scope: &http::HttpScope,
        _cancel: &http::CancelToken,
    ) -> Result<http::Response, http::HttpError> {
        let method = request.method.as_str();
        let reply = self
            .0
            .replies
            .http
            .iter()
            .find(|reply| {
                reply.request.method.eq_ignore_ascii_case(method) && reply.request.url == request.url
            })
            .ok_or_else(|| {
                http::HttpError::Network(format!("the fixture has no reply for {method} {}", request.url))
            })?;
        Ok(http::Response {
            status: reply.response.status,
            url: request.url,
            redirected: false,
            headers: reply
                .response
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            body: reply.response.body(),
        })
    }
}

impl services::Exec for Shared {
    fn run(
        &self,
        profile: &exec::Profile,
        values: &BTreeMap<String, exec::Value>,
        _cancel: &AtomicBool,
    ) -> Result<exec::Outcome, exec::ExecError> {
        let args = profile.bind(values)?;
        let names = match profile.target() {
            exec::Target::Script(script) => vec![profile.name().to_owned(), format!("@script:{script}")],
            exec::Target::Executable(_) => vec![profile.name().to_owned()],
        };
        let reply = self
            .0
            .replies
            .exec
            .iter()
            .find(|reply| {
                names.contains(&reply.profile) && reply.args.as_ref().is_none_or(|want| *want == args)
            })
            .ok_or_else(|| {
                exec::ExecError::Unavailable(format!(
                    "the fixture has no reply for running {}",
                    profile.name()
                ))
            })?;
        Ok(exec::Outcome {
            exit: exec::Exit::Code(reply.status),
            output: profile.options().return_output.then(|| exec::Output {
                stdout: reply.stdout.clone(),
                stderr: reply.stderr.clone(),
                truncated: false,
            }),
        })
    }
}

impl services::Storage for Shared {
    fn open(&self, namespace: &str, limits: Limits, synced: Option<&str>) -> Result<Arc<Namespace>, Failure> {
        let mut opened = lock(&self.0.opened);
        let store = self.0.storage.open(namespace, limits, synced)?;
        if opened.is_none() {
            let seeded = self
                .0
                .replies
                .storage
                .iter()
                .enumerate()
                .try_for_each(|(index, data)| {
                    store
                        .with(|store| {
                            store.upsert_within_limits(
                                &format!("fixture record {index}"),
                                NewRecord {
                                    data: data.clone(),
                                    blobs: Vec::new(),
                                },
                            )
                        })
                        .map(drop)
                });
            if let Err(failure) = seeded {
                self.0.storage.discard(namespace)?;
                return Err(failure);
            }
            *opened = Some(store.clone());
        }
        Ok(store)
    }

    fn discard(&self, namespace: &str) -> Result<(), Failure> {
        self.0.storage.discard(namespace)
    }
}

impl services::Clipboard for Shared {
    fn read(&self) -> Result<Option<Value>, Failure> {
        match &self.0.replies.clipboard {
            Some(Value::Null) => Ok(None),
            Some(content) => Ok(Some(content.clone())),
            None => Err(missing("reading the clipboard".into())),
        }
    }

    fn write_text(&self, text: &str) -> Result<(), Failure> {
        lock(&self.0.effects).clipboard.push(text.into());
        Ok(())
    }

    fn watch(&self, changed: Box<dyn Fn(Value) + Send + Sync>) -> Result<Subscription, Failure> {
        let id = self.0.subscriptions.fetch_add(1, Ordering::Relaxed);
        lock(&self.0.watchers).push((id, Arc::from(changed)));
        Ok(Box::new(DropGuard::new(Arc::downgrade(&self.0), move |state| {
            if let Some(state) = state.upgrade() {
                lock(&state.watchers).retain(|(w, _)| *w != id);
            }
        })))
    }
}

impl services::Dictionary for Shared {
    fn lookup(&self, word: &str) -> Result<Value, Failure> {
        self.0
            .replies
            .dictionary
            .get(word)
            .map(|entries| Value::from(entries.clone()))
            .ok_or_else(|| missing(format!("looking up {}", Value::from(word))))
    }
}

impl services::Calculator for Shared {
    fn evaluate(&self, expression: &str, _cancelled: &AtomicBool) -> Result<Value, Failure> {
        self.0
            .replies
            .calculator
            .get(expression)
            .cloned()
            .ok_or_else(|| missing(format!("working out {}", Value::from(expression))))
    }
}

impl services::Snippets for Shared {
    fn save(&self, draft: services::SnippetDraft, replaces: Option<&str>) -> Result<Value, Failure> {
        let draft = dupin_core::snippets::Snippet {
            keyword: draft.keyword,
            name: draft.name,
            text: draft.text,
        }
        .normalized();
        let mut snippets = lock(&self.0.snippets);
        let problems =
            dupin_core::snippets::check_save(&snippets.declared, &snippets.stored, &draft, replaces);
        if problems.is_empty() {
            snippets.stored.retain(|snippet| {
                Some(snippet.keyword.as_str()) != replaces && snippet.keyword != draft.keyword
            });
            snippets.stored.push(draft);
            snippets.stored.sort_by(|a, b| a.keyword.cmp(&b.keyword));
            snippets.changed = true;
        }
        serde_json::to_value(problems).map_err(|error| Failure::new("failed", error.to_string()))
    }

    fn delete(&self, keyword: &str) -> Result<bool, Failure> {
        let mut snippets = lock(&self.0.snippets);
        let before = snippets.stored.len();
        snippets.stored.retain(|snippet| snippet.keyword != keyword);
        let deleted = snippets.stored.len() != before;
        snippets.changed |= deleted;
        Ok(deleted)
    }
}

impl Shared {
    fn windows(&self) -> Result<&windows::Service<windows::Fixture>, Failure> {
        self.0
            .windows
            .as_ref()
            .ok_or_else(|| missing("reading or moving windows".into()))
    }

    fn apps(&self) -> Result<&apps::Service<apps::Fixture>, Failure> {
        self.0
            .apps
            .as_ref()
            .ok_or_else(|| missing("listing or quitting running apps".into()))
    }

    fn audio(&self) -> Result<&audio::Service<audio::Fixture>, Failure> {
        self.0
            .audio
            .as_ref()
            .ok_or_else(|| missing("listing or changing sound devices".into()))
    }

    fn reminders(&self) -> Result<&reminders::Service<reminders::Fixture>, Failure> {
        self.0
            .reminders
            .as_ref()
            .ok_or_else(|| missing("reading or completing reminders".into()))
    }

    fn contacts(&self) -> Result<&contacts::Service<contacts::Fixture>, Failure> {
        self.0
            .contacts
            .as_ref()
            .ok_or_else(|| missing("reading contacts".into()))
    }

    fn bluetooth(&self) -> Result<&bluetooth::Service<bluetooth::Fixture>, Failure> {
        self.0
            .bluetooth
            .as_ref()
            .ok_or_else(|| missing("listing or connecting Bluetooth devices".into()))
    }

    fn context(&self) -> Result<&context::Service<context::Fixture>, Failure> {
        self.0
            .context
            .as_ref()
            .ok_or_else(|| missing("reading what you were using".into()))
    }
}

fn encoded(value: impl serde::Serialize) -> Result<Value, Failure> {
    serde_json::to_value(value).map_err(|error| Failure::new("failed", error.to_string()))
}

impl services::Windows for Shared {
    fn displays(&self) -> Result<Value, Failure> {
        encoded(self.windows()?.displays()?)
    }

    fn focused(&self) -> Result<Value, Failure> {
        encoded(self.windows()?.focused()?)
    }

    fn set_frame(&self, frame: windows::Frame, authority: Authority<'_>) -> Result<Value, Failure> {
        encoded(self.windows()?.set_frame(frame, authority)?)
    }
}

impl services::Apps for Shared {
    fn running(&self) -> Result<Value, Failure> {
        encoded(self.apps()?.running())
    }

    fn hide(&self, target: &apps::Target, authority: Authority<'_>) -> Result<Value, Failure> {
        encoded(self.apps()?.hide(target, authority)?)
    }

    fn quit(&self, target: &apps::Target, force: bool, authority: Authority<'_>) -> Result<Value, Failure> {
        encoded(self.apps()?.quit(target, force, authority)?)
    }
}

impl services::Audio for Shared {
    fn devices(&self) -> Result<Value, Failure> {
        services::Audio::devices(self.audio()?)
    }

    fn set_default(
        &self,
        direction: audio::Direction,
        id: &str,
        authority: Authority<'_>,
    ) -> Result<Value, Failure> {
        services::Audio::set_default(self.audio()?, direction, id, authority)
    }

    fn set_volume(&self, id: &str, volume: f64, authority: Authority<'_>) -> Result<Value, Failure> {
        services::Audio::set_volume(self.audio()?, id, volume, authority)
    }

    fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<Value, Failure> {
        services::Audio::set_muted(self.audio()?, id, muted, authority)
    }
}

impl services::Reminders for Shared {
    fn list(
        &self,
        query: Option<&str>,
        completed_days: u32,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        let query = reminders::Query::new(query, completed_days, Some(limit))?;
        encoded(self.reminders()?.list(&query, stop)?)
    }

    fn complete(&self, id: &str, authority: Authority<'_>) -> Result<bool, Failure> {
        Ok(self.reminders()?.complete(id, authority)?)
    }
}

impl services::Contacts for Shared {
    fn list(
        &self,
        start: &contacts::Start,
        limit: Option<usize>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        encoded(self.contacts()?.list(start, limit, stop)?)
    }

    fn get(&self, id: &str) -> Result<Value, Failure> {
        encoded(self.contacts()?.get(id)?)
    }
}

impl services::Bluetooth for Shared {
    fn devices(&self) -> Result<Value, Failure> {
        encoded(self.bluetooth()?.devices()?)
    }

    fn set_connected(
        &self,
        address: &bluetooth::Address,
        connect: bool,
        proceed: &mut dyn FnMut() -> Result<(), Failure>,
    ) -> Result<Value, Failure> {
        encoded(self.bluetooth()?.set_connected(address, connect, proceed)?)
    }
}

impl services::Context for Shared {
    fn frontmost(&self) -> Result<Value, Failure> {
        encoded(self.context()?.frontmost())
    }

    fn document(&self) -> Result<Value, Failure> {
        encoded(self.context()?.document())
    }
}

impl services::Calendar for Shared {
    fn window(&self, from: i64, to: i64) -> Result<(u32, u32), Failure> {
        let today = self.0.now.div_euclid(DAY_MS) * DAY_MS;
        let days = |span: i64| (span.max(0) + DAY_MS - 1) / DAY_MS;
        let past = days(today - from);
        let future = days(to - (today + DAY_MS));
        Ok((
            past.min(u32::MAX as i64) as u32,
            future.min(u32::MAX as i64) as u32,
        ))
    }

    fn events(&self, read: &services::EventsRead<'_>, _scope: &Scope) -> Result<Value, Failure> {
        let services::EventsRead {
            from,
            to,
            query,
            limit,
            order,
            joinable,
        } = *read;
        let at = |event: &Value, key: &str| event.get(key).and_then(Value::as_i64);
        let text = |event: &Value, key: &str| {
            event
                .get(key)
                .and_then(Value::as_str)
                .map(|text| calendar::Meeting::removed_from(text).to_lowercase())
                .unwrap_or_default()
        };
        let query = query.unwrap_or_default().to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        let mut events: Vec<&Value> = self
            .0
            .replies
            .calendar
            .iter()
            .filter(|event| {
                at(event, "start").is_some_and(|start| start < to)
                    && at(event, "end").is_some_and(|end| end > from)
            })
            .filter(|event| {
                let (title, location) = (text(event, "title"), text(event, "location"));
                terms
                    .iter()
                    .all(|term| title.contains(term) || location.contains(term))
            })
            .filter(|event| {
                !joinable
                    || (event.get("meeting").is_some_and(|meeting| !meeting.is_null())
                        && event.get("allDay") != Some(&Value::Bool(true)))
            })
            .collect();
        let id = |event: &Value| {
            event
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        events.sort_by_key(|event| (at(event, "start"), id(event)));
        if joinable {
            events.sort_by_key(|event| {
                let start = at(event, "start");
                (start.map(|start| start.abs_diff(from)), start, id(event))
            });
        } else if order == calendar::Order::Latest {
            events.reverse();
        }
        Ok(Value::from(
            events.into_iter().take(limit).cloned().collect::<Vec<_>>(),
        ))
    }
}
