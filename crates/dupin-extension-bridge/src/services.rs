//! The host services the bridge calls once the broker allows an operation. Each is a narrow
//! trait, so the app supplies the macOS-backed ones and tests supply fixtures; none of them
//! checks authority, prompts or knows which package asked.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dupin_extension_http as http;
use dupin_host_services::{Authority, apps, audio, bluetooth, calendar, exec, windows};
use serde::Serialize;
use serde_json::Value;

/// Why a host request failed, as the guest's `DupinError` receives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub(crate) code: String,
    pub(crate) message: String,
    /// The scope at stake, as grant files name it, such as `clipboard:read`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scope: Option<String>,
    /// What granting the scope allows, as consent shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    /// The macOS access the scope also needs, as Settings → Permissions names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) permission: Option<String>,
}

impl Failure {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            scope: None,
            description: None,
            permission: None,
        }
    }

    /// What went wrong, as `DupinError.code` names it, such as `needs-consent`.
    pub fn code(&self) -> &str {
        &self.code
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid", message)
    }

    pub(crate) fn scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = Some(scope.into());
        self
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub trait Http: Send + Sync {
    /// Fetches `request` within `scope` until `cancel` fires. The app's implementation is
    /// [`http::HttpService::fetch`].
    fn fetch(
        &self,
        request: http::Request,
        scope: &http::HttpScope,
        cancel: &http::CancelToken,
    ) -> Result<http::Response, http::HttpError>;
}

impl Http for http::HttpService {
    fn fetch(
        &self,
        request: http::Request,
        scope: &http::HttpScope,
        cancel: &http::CancelToken,
    ) -> Result<http::Response, http::HttpError> {
        http::HttpService::fetch(self, request, scope, cancel)
    }
}

pub trait Exec: Send + Sync {
    /// Runs `profile` with `values`, as [`exec::run`] does with the app's script catalogue
    /// and runner.
    fn run(
        &self,
        profile: &exec::Profile,
        values: &BTreeMap<String, exec::Value>,
        cancel: &AtomicBool,
    ) -> Result<exec::Outcome, exec::ExecError>;
}

/// Packages' encrypted namespaces. The app's and the tests' implementation is
/// [`crate::PackageStorage`]; the bridge picks the namespace and the limits from the permit.
pub trait Storage: Send + Sync {
    /// `namespace`, open with `limits`, which apply at once if they changed since it opened.
    /// With `synced`, the package holds `storage:sync` and its namespace syncs under that name
    /// while sync is on; without, it stays on this Mac.
    fn open(
        &self,
        namespace: &str,
        limits: dupin_storage::Limits,
        synced: Option<&str>,
    ) -> Result<Arc<crate::storage::Namespace>, Failure>;
    /// The name `package`'s namespace syncs under on every Mac, when it has one: only a
    /// package installed from Git, whose source names it the same everywhere.
    fn synced_name(&self, package: &crate::PackageId) -> Option<String> {
        let _ = package;
        None
    }
    /// Deletes `namespace` and everything in it.
    fn discard(&self, namespace: &str) -> Result<(), Failure>;
}

impl<T: Storage> Storage for Arc<T> {
    fn open(
        &self,
        namespace: &str,
        limits: dupin_storage::Limits,
        synced: Option<&str>,
    ) -> Result<Arc<crate::storage::Namespace>, Failure> {
        T::open(self, namespace, limits, synced)
    }

    fn synced_name(&self, package: &crate::PackageId) -> Option<String> {
        T::synced_name(self, package)
    }

    fn discard(&self, namespace: &str) -> Result<(), Failure> {
        T::discard(self, namespace)
    }
}

/// Keeps a watch going while it is held.
pub type Subscription = Box<dyn Send + Sync>;

pub trait Clipboard: Send + Sync {
    /// The current clipboard as `{ "type": "text", "text": … }` or another content type, or
    /// none when it is empty or withheld.
    fn read(&self) -> Result<Option<Value>, Failure>;
    fn write_text(&self, text: &str) -> Result<(), Failure>;
    /// Puts a validated image on the clipboard.
    fn write_image(&self, _image: dupin_host_services::clipboard::Image) -> Result<(), Failure> {
        Err(Failure::new("unavailable", "images can't be copied here"))
    }
    /// Puts files on the clipboard as Finder's Copy does. The bridge has checked that a watch
    /// delivered them to the package.
    fn write_files(&self, _paths: &[std::path::PathBuf]) -> Result<(), Failure> {
        Err(Failure::new("unavailable", "files can't be copied here"))
    }
    /// Calls `changed` with each copy, shaped as [`Clipboard::read`] returns it.
    fn watch(&self, changed: Box<dyn Fn(Value) + Send + Sync>) -> Result<Subscription, Failure>;
}

pub trait Dictionary: Send + Sync {
    /// The entries for `word`, as a JSON array.
    fn lookup(&self, word: &str) -> Result<Value, Failure>;
}

pub trait Calculator: Send + Sync {
    /// `expression` worked out, as a JSON object, or `null` when it isn't a calculation the
    /// calculator answers in time. `cancelled` turns true once nobody waits for the answer.
    fn evaluate(&self, expression: &str, cancelled: &AtomicBool) -> Result<Value, Failure>;
}

/// A snippet a package asks Dupin to store, as the guest sent it, before Dupin checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetDraft {
    pub keyword: String,
    pub name: Option<String>,
    pub text: String,
}

/// The snippets the user stores in Dupin, which only the user's own actions change.
pub trait Snippets: Send + Sync {
    /// Stores `draft` in place of the stored snippet with the keyword `replaces`, or as a new
    /// one without it. Returns what is wrong with each field, by field name, as a JSON object
    /// that is empty when the snippet was stored.
    fn save(&self, draft: SnippetDraft, replaces: Option<&str>) -> Result<Value, Failure>;
    /// Deletes the stored snippet `keyword`, and says whether there was one. config.toml's
    /// snippets are not stored and stay.
    fn delete(&self, keyword: &str) -> Result<bool, Failure>;
}

pub trait Calendar: Send + Sync {
    /// The whole local days before and after today that `[from, to)` (milliseconds since the
    /// epoch) reaches, which the broker checks against the declared window.
    fn window(&self, from: i64, to: i64) -> Result<(u32, u32), Failure>;
    /// The events `read` asks for, inside `scope`'s window, as a JSON array whose `start` and
    /// `end` are milliseconds since the epoch. An event's `meeting`, when it has one, carries
    /// the link that joins its call as `url`, which the bridge holds rather than hand over.
    fn events(&self, read: &EventsRead<'_>, scope: &dupin_broker::Scope) -> Result<Value, Failure>;
}

/// A read of calendar events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventsRead<'a> {
    /// Milliseconds since the epoch; the events overlap `[from, to)`.
    pub from: i64,
    pub to: i64,
    /// Words that each event's title or location holds.
    pub query: Option<&'a str>,
    /// The most events, from the end `order` names.
    pub limit: usize,
    pub order: calendar::Order,
    /// Only events with a call to join, picked before `limit` applies.
    pub joinable: bool,
}

pub trait Windows: Send + Sync {
    /// Every display, the primary one first, as a JSON array.
    fn displays(&self) -> Result<Value, Failure>;
    /// The focused window of the app in front of Dupin and that app, or `null`.
    fn focused(&self) -> Result<Value, Failure>;
    /// Moves and resizes that window to `frame`, returning the frame it took. Each change here
    /// and in the services below checks `authority` once its target is found, just before the
    /// OS call that makes it.
    fn set_frame(&self, frame: windows::Frame, authority: Authority<'_>) -> Result<Value, Failure>;
}

pub trait Context: Send + Sync {
    /// The app in front when the panel opened, or `null`.
    fn frontmost(&self) -> Result<Value, Failure>;
    /// The file the front app's focused window showed then, or `null`.
    fn document(&self) -> Result<Value, Failure>;
}

pub trait Contacts: Send + Sync {
    /// Up to `limit` contacts from `start`, in the contacts service's shape, as
    /// `{ contacts, next }`, reading no further once `stop` says so.
    fn list(
        &self,
        start: &dupin_host_services::contacts::Start,
        limit: Option<usize>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure>;
    /// The contact with `id`, or `null` when no contact has it.
    fn get(&self, id: &str) -> Result<Value, Failure>;
}

pub trait Apps: Send + Sync {
    /// The regular apps that run now, as a JSON array.
    fn running(&self) -> Result<Value, Failure>;
    /// Hides the app `target` names: what it did, or `null` when no such app runs.
    fn hide(&self, target: &apps::Target, authority: Authority<'_>) -> Result<Value, Failure>;
    /// Asks the app to quit, or with `force` stops it: what it did, or `null`.
    fn quit(&self, target: &apps::Target, force: bool, authority: Authority<'_>) -> Result<Value, Failure>;
}

pub trait Audio: Send + Sync {
    /// The sound devices, as `{ outputs, inputs }`.
    fn devices(&self) -> Result<Value, Failure>;
    /// Makes a listed device the default for `direction`: the device as it is now.
    fn set_default(
        &self,
        direction: audio::Direction,
        id: &str,
        authority: Authority<'_>,
    ) -> Result<Value, Failure>;
    /// Sets a listed output's volume, from 0 to 1: the device as it is now.
    fn set_volume(&self, id: &str, volume: f64, authority: Authority<'_>) -> Result<Value, Failure>;
    /// Mutes or unmutes a listed output: the device as it is now.
    fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<Value, Failure>;
}

impl<A: audio::Audio> Audio for audio::Service<A> {
    fn devices(&self) -> Result<Value, Failure> {
        json(audio::Service::devices(self)?)
    }
    fn set_default(
        &self,
        direction: audio::Direction,
        id: &str,
        authority: Authority<'_>,
    ) -> Result<Value, Failure> {
        json(audio::Service::set_default(self, direction, id, authority)?)
    }
    fn set_volume(&self, id: &str, volume: f64, authority: Authority<'_>) -> Result<Value, Failure> {
        json(audio::Service::set_volume(self, id, volume, authority)?)
    }
    fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<Value, Failure> {
        json(audio::Service::set_muted(self, id, muted, authority)?)
    }
}

fn json(value: impl Serialize) -> Result<Value, Failure> {
    serde_json::to_value(value).map_err(|error| Failure::new("failed", error.to_string()))
}

pub trait Bluetooth: Send + Sync {
    /// The paired devices, as a JSON array.
    fn devices(&self) -> Result<Value, Failure>;
    /// Connects the paired device at `address`, or with `connect` false disconnects it: what it
    /// did, or `null` when no paired device has that address. `proceed` is asked just before the
    /// device is changed, and its error leaves the device as it was.
    fn set_connected(
        &self,
        address: &bluetooth::Address,
        connect: bool,
        proceed: &mut dyn FnMut() -> Result<(), Failure>,
    ) -> Result<Value, Failure>;
}

/// What a host service is missing, such as one a headless run has no use for.
pub struct Unavailable(pub &'static str);

impl Unavailable {
    fn failure(&self) -> Failure {
        Failure::new("unavailable", self.0)
    }
}

impl Http for Unavailable {
    fn fetch(
        &self,
        _request: http::Request,
        _scope: &http::HttpScope,
        _cancel: &http::CancelToken,
    ) -> Result<http::Response, http::HttpError> {
        Err(http::HttpError::Network(self.0.into()))
    }
}

impl Exec for Unavailable {
    fn run(
        &self,
        _profile: &exec::Profile,
        _values: &BTreeMap<String, exec::Value>,
        _cancel: &AtomicBool,
    ) -> Result<exec::Outcome, exec::ExecError> {
        Err(exec::ExecError::Unavailable(self.0.into()))
    }
}

impl Storage for Unavailable {
    fn open(
        &self,
        _namespace: &str,
        _limits: dupin_storage::Limits,
        _synced: Option<&str>,
    ) -> Result<Arc<crate::storage::Namespace>, Failure> {
        Err(self.failure())
    }
    fn discard(&self, _namespace: &str) -> Result<(), Failure> {
        Err(self.failure())
    }
}

impl Clipboard for Unavailable {
    fn read(&self) -> Result<Option<Value>, Failure> {
        Err(self.failure())
    }
    fn write_text(&self, _text: &str) -> Result<(), Failure> {
        Err(self.failure())
    }
    fn watch(&self, _changed: Box<dyn Fn(Value) + Send + Sync>) -> Result<Subscription, Failure> {
        Err(self.failure())
    }
}

impl Dictionary for Unavailable {
    fn lookup(&self, _word: &str) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Calculator for Unavailable {
    fn evaluate(&self, _expression: &str, _cancelled: &AtomicBool) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Snippets for Unavailable {
    fn save(&self, _draft: SnippetDraft, _replaces: Option<&str>) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn delete(&self, _keyword: &str) -> Result<bool, Failure> {
        Err(self.failure())
    }
}

impl Calendar for Unavailable {
    fn window(&self, _from: i64, _to: i64) -> Result<(u32, u32), Failure> {
        Err(self.failure())
    }
    fn events(&self, _read: &EventsRead<'_>, _scope: &dupin_broker::Scope) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Windows for Unavailable {
    fn displays(&self) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn focused(&self) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn set_frame(&self, _frame: windows::Frame, _authority: Authority<'_>) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Context for Unavailable {
    fn frontmost(&self) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn document(&self) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Contacts for Unavailable {
    fn list(
        &self,
        _start: &dupin_host_services::contacts::Start,
        _limit: Option<usize>,
        _stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn get(&self, _id: &str) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Apps for Unavailable {
    fn running(&self) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn hide(&self, _target: &apps::Target, _authority: Authority<'_>) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn quit(
        &self,
        _target: &apps::Target,
        _force: bool,
        _authority: Authority<'_>,
    ) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Audio for Unavailable {
    fn devices(&self) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn set_default(
        &self,
        _direction: audio::Direction,
        _id: &str,
        _authority: Authority<'_>,
    ) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn set_volume(&self, _id: &str, _volume: f64, _authority: Authority<'_>) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn set_muted(&self, _id: &str, _muted: bool, _authority: Authority<'_>) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl Bluetooth for Unavailable {
    fn devices(&self) -> Result<Value, Failure> {
        Err(self.failure())
    }
    fn set_connected(
        &self,
        _address: &bluetooth::Address,
        _connect: bool,
        _proceed: &mut dyn FnMut() -> Result<(), Failure>,
    ) -> Result<Value, Failure> {
        Err(self.failure())
    }
}

impl From<dupin_host_services::ServiceError> for Failure {
    fn from(error: dupin_host_services::ServiceError) -> Self {
        Failure {
            permission: error.permission().map(|permission| permission.name().to_owned()),
            ..Failure::new(error.code(), error.to_string())
        }
    }
}

/// Every service the bridge can reach.
pub struct Services {
    pub http: Box<dyn Http>,
    pub exec: Box<dyn Exec>,
    pub storage: Box<dyn Storage>,
    pub clipboard: Box<dyn Clipboard>,
    pub dictionary: Box<dyn Dictionary>,
    pub calculator: Box<dyn Calculator>,
    pub snippets: Box<dyn Snippets>,
    pub calendar: Box<dyn Calendar>,
    pub windows: Box<dyn Windows>,
    pub context: Box<dyn Context>,
    pub apps: Box<dyn Apps>,
    pub audio: Box<dyn Audio>,
    pub contacts: Box<dyn Contacts>,
    pub bluetooth: Box<dyn Bluetooth>,
}

impl Services {
    /// No service at all: every allowed operation then fails as unavailable.
    pub fn none() -> Self {
        Self {
            http: Box::new(Unavailable("network access isn't available")),
            exec: Box::new(Unavailable("running programs isn't available")),
            storage: Box::new(Unavailable("storage isn't available")),
            clipboard: Box::new(Unavailable("the clipboard isn't available")),
            dictionary: Box::new(Unavailable("the dictionary isn't available")),
            calculator: Box::new(Unavailable("the calculator isn't available")),
            snippets: Box::new(Unavailable("snippets aren't available")),
            calendar: Box::new(Unavailable("calendars aren't available")),
            windows: Box::new(Unavailable("windows aren't available")),
            context: Box::new(Unavailable("what you were using isn't available")),
            apps: Box::new(Unavailable("the running apps aren't available")),
            audio: Box::new(Unavailable("sound devices aren't available")),
            contacts: Box::new(Unavailable("contacts aren't available")),
            bluetooth: Box::new(Unavailable("Bluetooth devices aren't available")),
        }
    }
}

#[cfg(test)]
pub(crate) mod fixture {
    //! In-memory services for tests: nothing here touches the network, the clipboard, calendars,
    //! windows or the file system.

    use std::collections::BTreeMap;
    use std::mem::DropGuard;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use super::*;

    /// Snippets by keyword, refusing a keyword with a space as Dupin does.
    #[derive(Clone, Default)]
    pub(crate) struct Snippets(pub(crate) Arc<Mutex<BTreeMap<String, SnippetDraft>>>);

    impl super::Snippets for Snippets {
        fn save(&self, draft: SnippetDraft, replaces: Option<&str>) -> Result<Value, Failure> {
            if draft.keyword.contains(' ') {
                return Ok(serde_json::json!({ "keyword": "A keyword has no spaces" }));
            }
            let mut stored = self.0.lock().unwrap();
            if let Some(replaced) = replaces {
                stored.remove(replaced);
            }
            stored.insert(draft.keyword.clone(), draft);
            Ok(serde_json::json!({}))
        }
        fn delete(&self, keyword: &str) -> Result<bool, Failure> {
            Ok(self.0.lock().unwrap().remove(keyword).is_some())
        }
    }

    /// Answers every fetch with `body`, recording each request. While `hold` is set, a fetch
    /// waits until it receives a message or is cancelled.
    #[derive(Default)]
    pub(crate) struct Http {
        pub(crate) body: String,
        pub(crate) hold: Mutex<Option<mpsc::Receiver<()>>>,
        pub(crate) requests: Mutex<Vec<http::Request>>,
        pub(crate) finished: AtomicUsize,
    }

    impl super::Http for Arc<Http> {
        fn fetch(
            &self,
            request: http::Request,
            _scope: &http::HttpScope,
            cancel: &http::CancelToken,
        ) -> Result<http::Response, http::HttpError> {
            self.requests.lock().unwrap().push(request.clone());
            if let Some(hold) = &*self.hold.lock().unwrap() {
                while let Err(mpsc::RecvTimeoutError::Timeout) = hold.recv_timeout(Duration::from_millis(2)) {
                    if cancel.is_cancelled() {
                        return Err(http::HttpError::Cancelled);
                    }
                }
            }
            self.finished.fetch_add(1, Ordering::Relaxed);
            Ok(http::Response {
                status: 200,
                url: request.url,
                redirected: false,
                headers: vec![("content-type".into(), "application/json".into())],
                body: self.body.clone().into_bytes(),
            })
        }
    }

    /// Records each profile it is asked to run and exits 0 with `stdout`.
    #[derive(Default)]
    pub(crate) struct Exec {
        pub(crate) stdout: String,
        pub(crate) runs: Mutex<Vec<(String, BTreeMap<String, exec::Value>)>>,
        /// The program and the timeout of each run, in the same order.
        pub(crate) launches: Mutex<Vec<(exec::Target, std::time::Duration)>>,
    }

    impl super::Exec for Arc<Exec> {
        fn run(
            &self,
            profile: &exec::Profile,
            values: &BTreeMap<String, exec::Value>,
            _cancel: &AtomicBool,
        ) -> Result<exec::Outcome, exec::ExecError> {
            profile.bind(values)?;
            self.runs
                .lock()
                .unwrap()
                .push((profile.name().into(), values.clone()));
            self.launches
                .lock()
                .unwrap()
                .push((profile.target().clone(), profile.options().timeout));
            Ok(exec::Outcome {
                exit: exec::Exit::Code(0),
                output: profile.options().return_output.then(|| exec::Output {
                    stdout: self.stdout.clone(),
                    stderr: String::new(),
                    truncated: false,
                }),
            })
        }
    }

    /// A clipboard holding `text`, whose watchers [`Clipboard::copy`] notifies.
    #[derive(Default)]
    pub(crate) struct Clipboard {
        pub(crate) text: Mutex<Option<String>>,
        watchers: Mutex<Vec<(u64, crate::watch::Deliver)>>,
        next: AtomicUsize,
    }

    impl Clipboard {
        /// Copies `text`, as another app would.
        pub(crate) fn copy(&self, text: &str) {
            *self.text.lock().unwrap() = Some(text.into());
            let watchers: Vec<_> = self
                .watchers
                .lock()
                .unwrap()
                .iter()
                .map(|(_, watcher)| watcher.clone())
                .collect();
            for watcher in watchers {
                watcher(serde_json::json!({ "type": "text", "text": text }));
            }
        }

        pub(crate) fn watchers(&self) -> usize {
            self.watchers.lock().unwrap().len()
        }
    }

    impl super::Clipboard for Arc<Clipboard> {
        fn read(&self) -> Result<Option<Value>, Failure> {
            Ok(self
                .text
                .lock()
                .unwrap()
                .clone()
                .map(|text| serde_json::json!({ "type": "text", "text": text })))
        }
        fn write_text(&self, text: &str) -> Result<(), Failure> {
            *self.text.lock().unwrap() = Some(text.into());
            Ok(())
        }
        fn write_image(&self, image: dupin_host_services::clipboard::Image) -> Result<(), Failure> {
            *self.text.lock().unwrap() = Some(format!("image of {} bytes", image.bytes.len()));
            Ok(())
        }
        fn write_files(&self, paths: &[std::path::PathBuf]) -> Result<(), Failure> {
            let paths: Vec<_> = paths.iter().map(|path| path.display().to_string()).collect();
            *self.text.lock().unwrap() = Some(paths.join("\n"));
            Ok(())
        }
        fn watch(&self, changed: Box<dyn Fn(Value) + Send + Sync>) -> Result<Subscription, Failure> {
            let id = self.next.fetch_add(1, Ordering::Relaxed) as u64;
            self.watchers.lock().unwrap().push((id, Arc::from(changed)));
            Ok(Box::new(DropGuard::new(self.clone(), move |clipboard| {
                clipboard.watchers.lock().unwrap().retain(|(w, _)| *w != id);
            })))
        }
    }

    pub(crate) struct Dictionary;

    impl super::Dictionary for Dictionary {
        fn lookup(&self, word: &str) -> Result<Value, Failure> {
            Ok(serde_json::json!([{
                "headword": word,
                "dictionary": "Fixture",
                "pronunciation": null,
                "groups": [{ "partOfSpeech": "noun", "note": null, "senses": [{ "definition": format!("the word {word}"), "examples": [], "senses": [] }] }],
                "sections": [],
                "truncated": false,
            }]))
        }
    }

    /// Answers `1+1`, and nothing else.
    pub(crate) struct Calculator;

    impl super::Calculator for Calculator {
        fn evaluate(&self, expression: &str, _cancelled: &AtomicBool) -> Result<Value, Failure> {
            Ok(if expression == "1+1" {
                serde_json::json!({ "result": "2", "number": "2", "parts": [{ "kind": "number", "text": "2" }] })
            } else {
                Value::Null
            })
        }
    }

    /// One display, and a focused window that each move records.
    #[derive(Default)]
    pub(crate) struct Windows {
        pub(crate) moves: Mutex<Vec<super::windows::Frame>>,
    }

    impl super::Windows for Arc<Windows> {
        fn displays(&self) -> Result<Value, Failure> {
            Ok(serde_json::json!([{
                "frame": { "x": 0, "y": 0, "width": 1440, "height": 900 },
                "visibleFrame": { "x": 0, "y": 25, "width": 1440, "height": 875 },
                "scale": 2,
            }]))
        }
        fn focused(&self) -> Result<Value, Failure> {
            Ok(serde_json::json!({
                "frame": { "x": 10, "y": 40, "width": 300, "height": 200 },
                "app": { "name": "Notes", "bundleId": "com.apple.Notes" },
            }))
        }
        fn set_frame(
            &self,
            frame: super::windows::Frame,
            authority: Authority<'_>,
        ) -> Result<Value, Failure> {
            authority.check()?;
            self.moves.lock().unwrap().push(frame);
            Ok(serde_json::to_value(frame).unwrap())
        }
    }

    /// Ada, with an address and a number, and Grace, with neither.
    pub(crate) struct Contacts(
        dupin_host_services::contacts::Service<dupin_host_services::contacts::Fixture>,
    );

    impl Default for Contacts {
        fn default() -> Self {
            let entry = |value: &str| dupin_host_services::contacts::Entry {
                label: None,
                value: value.into(),
            };
            Self(dupin_host_services::contacts::Service::new(
                dupin_host_services::contacts::Fixture {
                    access: dupin_broker::OsAccess::Allowed,
                    cards: vec![
                        dupin_host_services::contacts::Card {
                            id: "ada".into(),
                            name: "Ada Lovelace".into(),
                            organization: None,
                            emails: vec![entry("ada@example.com")],
                            phones: vec![entry("+44 20 7946 0000")],
                        },
                        dupin_host_services::contacts::Card {
                            id: "grace".into(),
                            name: "Grace Hopper".into(),
                            ..dupin_host_services::contacts::Card::default()
                        },
                    ],
                },
            ))
        }
    }

    impl super::Contacts for Contacts {
        fn list(
            &self,
            start: &dupin_host_services::contacts::Start,
            limit: Option<usize>,
            stop: &dyn Fn() -> bool,
        ) -> Result<Value, Failure> {
            Ok(serde_json::to_value(self.0.list(start, limit, stop)?).unwrap())
        }
        fn get(&self, id: &str) -> Result<Value, Failure> {
            Ok(serde_json::to_value(self.0.get(id)?).unwrap())
        }
    }

    /// Notes and an editor running; the editor refuses a plain quit.
    pub(crate) struct Apps(super::apps::Service<super::apps::Fixture>);

    impl Default for Apps {
        fn default() -> Self {
            let app = |name: &str, pid: u32| super::apps::RunningApp {
                name: name.into(),
                bundle_id: Some(format!("com.example.{}", name.to_lowercase())),
                pid,
                path: Some(format!("/Applications/{name}.app")),
                active: false,
                hidden: false,
            };
            Self(super::apps::Service::new(super::apps::Fixture::new(
                vec![app("Notes", 10), app("Editor", 11)],
                vec![11],
            )))
        }
    }

    impl super::Apps for Arc<Apps> {
        fn running(&self) -> Result<Value, Failure> {
            Ok(serde_json::to_value(self.0.running()).unwrap())
        }
        fn hide(&self, target: &super::apps::Target, authority: Authority<'_>) -> Result<Value, Failure> {
            Ok(serde_json::to_value(self.0.hide(target, authority)?).unwrap())
        }
        fn quit(
            &self,
            target: &super::apps::Target,
            force: bool,
            authority: Authority<'_>,
        ) -> Result<Value, Failure> {
            Ok(serde_json::to_value(self.0.quit(target, force, authority)?).unwrap())
        }
    }

    /// The devices of [`audio`], with a change that can be held while it looks its device up, as
    /// a slow CoreAudio read would hold it, until the test lets it go on.
    pub(crate) struct Audio {
        pub(crate) service: super::audio::Service<super::audio::Fixture>,
        pub(crate) hold: Mutex<Option<mpsc::Receiver<()>>>,
        pub(crate) looking: AtomicBool,
    }

    impl Default for Audio {
        fn default() -> Self {
            Self {
                service: audio(),
                hold: Mutex::default(),
                looking: AtomicBool::default(),
            }
        }
    }

    impl Audio {
        fn look_up(&self) {
            self.looking.store(true, Ordering::Relaxed);
            if let Some(hold) = self.hold.lock().unwrap().take() {
                hold.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        }
    }

    impl super::Audio for Arc<Audio> {
        fn devices(&self) -> Result<Value, Failure> {
            super::Audio::devices(&self.service)
        }
        fn set_default(
            &self,
            direction: super::audio::Direction,
            id: &str,
            authority: Authority<'_>,
        ) -> Result<Value, Failure> {
            self.look_up();
            super::Audio::set_default(&self.service, direction, id, authority)
        }
        fn set_volume(&self, id: &str, volume: f64, authority: Authority<'_>) -> Result<Value, Failure> {
            self.look_up();
            super::Audio::set_volume(&self.service, id, volume, authority)
        }
        fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<Value, Failure> {
            self.look_up();
            super::Audio::set_muted(&self.service, id, muted, authority)
        }
    }

    /// Speakers and a microphone as the defaults, and Bluetooth headphones beside them.
    fn audio() -> super::audio::Service<super::audio::Fixture> {
        use super::audio::{Device, Devices, Fixture, Service, Transport};
        let device = |id: &str, name: &str, transport, default| Device {
            id: id.into(),
            name: name.into(),
            transport,
            default,
            volume: None,
            muted: None,
        };
        let output = |id, name, transport, default, volume| Device {
            volume: Some(volume),
            muted: Some(false),
            ..device(id, name, transport, default)
        };
        Service::new(Fixture::new(Devices {
            outputs: vec![
                output("speakers", "Speakers", Transport::BuiltIn, true, 0.5),
                output("headphones", "Headphones", Transport::Bluetooth, false, 0.25),
            ],
            inputs: vec![device("microphone", "Microphone", Transport::BuiltIn, true)],
        }))
    }

    /// Headphones that are paired but not connected, and a keyboard that is connected and
    /// refuses to disconnect. While `hold` is set, connecting or disconnecting returns only
    /// once it is sent to or dropped, after the device has changed.
    pub(crate) struct Bluetooth {
        service: super::bluetooth::Service<HeldDevices>,
        pub(crate) hold: Arc<Mutex<Option<mpsc::Receiver<()>>>>,
        /// Whether each attempt that reached a device connects it.
        pub(crate) attempts: Arc<Mutex<Vec<bool>>>,
        /// The requests that reached the service, past the bridge's checks.
        pub(crate) requests: AtomicUsize,
    }

    struct HeldDevices {
        devices: super::bluetooth::Fixture,
        hold: Arc<Mutex<Option<mpsc::Receiver<()>>>>,
        attempts: Arc<Mutex<Vec<bool>>>,
    }

    impl super::bluetooth::Bluetooth for HeldDevices {
        fn access(&self) -> dupin_broker::OsAccess {
            self.devices.access()
        }
        fn paired(&self) -> Vec<super::bluetooth::Device> {
            self.devices.paired()
        }
        fn set_connected(
            &self,
            address: &super::bluetooth::Address,
            connect: bool,
            proceed: &mut dyn FnMut() -> bool,
        ) {
            let mut asked = false;
            self.devices.set_connected(address, connect, &mut || {
                asked = proceed();
                asked
            });
            if !asked {
                return;
            }
            self.attempts.lock().unwrap().push(connect);
            if let Some(hold) = &*self.hold.lock().unwrap() {
                let _ = hold.recv();
            }
        }
    }

    impl Default for Bluetooth {
        fn default() -> Self {
            let address = |text: &str| super::bluetooth::Address::parse(text).unwrap();
            let device = |name: &str, text: &str, connected, kind| super::bluetooth::Device {
                name: name.into(),
                address: address(text),
                connected,
                kind,
            };
            let devices = super::bluetooth::Fixture::new(
                vec![
                    device(
                        "Headphones",
                        "AA:BB:CC:DD:EE:01",
                        false,
                        super::bluetooth::Kind::Headphones,
                    ),
                    device(
                        "Keyboard",
                        "AA:BB:CC:DD:EE:02",
                        true,
                        super::bluetooth::Kind::Keyboard,
                    ),
                ],
                vec![address("AA:BB:CC:DD:EE:02")],
            );
            let hold = Arc::default();
            let attempts = Arc::default();
            Self {
                service: super::bluetooth::Service::new(HeldDevices {
                    devices,
                    hold: Arc::clone(&hold),
                    attempts: Arc::clone(&attempts),
                }),
                hold,
                attempts,
                requests: AtomicUsize::default(),
            }
        }
    }

    impl super::Bluetooth for Arc<Bluetooth> {
        fn devices(&self) -> Result<Value, Failure> {
            Ok(serde_json::to_value(self.service.devices()?).unwrap())
        }
        fn set_connected(
            &self,
            address: &super::bluetooth::Address,
            connect: bool,
            proceed: &mut dyn FnMut() -> Result<(), Failure>,
        ) -> Result<Value, Failure> {
            self.requests.fetch_add(1, Ordering::Relaxed);
            let outcome = self.service.set_connected(address, connect, proceed)?;
            Ok(serde_json::to_value(outcome).unwrap())
        }
    }

    /// An editor in front, showing a note.
    pub(crate) struct Context;

    impl super::Context for Context {
        fn frontmost(&self) -> Result<Value, Failure> {
            Ok(serde_json::json!({ "name": "Editor", "bundleId": "com.example.editor", "pid": 4242 }))
        }
        fn document(&self) -> Result<Value, Failure> {
            Ok(serde_json::json!({ "path": "/Users/me/notes.md" }))
        }
    }

    /// Today starts at `today`; one event a day at noon.
    pub(crate) struct Calendar {
        pub(crate) today: i64,
    }

    const DAY: i64 = 24 * 60 * 60 * 1000;

    impl super::Calendar for Calendar {
        fn window(&self, from: i64, to: i64) -> Result<(u32, u32), Failure> {
            let offset = |at: i64| (at - self.today).div_euclid(DAY);
            let days = |count: i64| u32::try_from(count.max(0)).unwrap_or(u32::MAX);
            Ok((days(-offset(from)), days(offset(to - 1))))
        }
        fn events(
            &self,
            read: &super::EventsRead<'_>,
            _scope: &dupin_broker::Scope,
        ) -> Result<Value, Failure> {
            let super::EventsRead {
                from,
                to,
                query,
                limit,
                ..
            } = *read;
            if query.is_some_and(|query| !"standup".contains(&query.trim().to_lowercase())) {
                return Ok(Value::Array(Vec::new()));
            }
            let first = (from - self.today).div_euclid(DAY);
            let events: Vec<_> = (first..)
                .map(|day| self.today + day * DAY + DAY / 2)
                .take_while(|start| *start < to)
                .filter(|start| *start >= from)
                .take(limit)
                .map(|start| {
                    serde_json::json!({ "id": format!("standup-{start}"), "title": "Standup", "start": start, "end": start + DAY / 24, "allDay": false, "calendar": { "name": "Work", "color": null }, "location": "Room 4 https://zoom.us/j/81234567890", "url": "https://zoom.us/j/81234567890", "link": format!("ical://ekevent/standup-{start}?method=show&options=more"), "meeting": { "provider": "Zoom", "url": "https://zoom.us/j/81234567890" } })
                })
                .collect();
            Ok(Value::Array(events))
        }
    }
}
