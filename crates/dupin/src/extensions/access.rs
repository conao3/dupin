use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use crate::platform::privacy::Prompts;
#[cfg(any(test, target_os = "macos"))]
use dupin_extension_bridge::Trigger;
#[cfg(target_os = "macos")]
use dupin_extension_bridge::services::Subscription;
use dupin_extension_bridge::services::{self, Services};
use dupin_extension_bridge::{Base, Bridge, Broker, Local, OsAccess, OsPermission, PackageStorage};
#[cfg(target_os = "macos")]
use dupin_extension_bridge::{Failure, Scope};
use dupin_extension_http::{HttpConfig, HttpService, Limits};
use dupin_host_services::exec;
#[cfg(target_os = "macos")]
use dupin_host_services::{
    Authority, apps, audio, bluetooth, calendar, clipboard, contacts, context, dictionary, reminders, windows,
};
#[cfg(target_os = "macos")]
use serde_json::Value;

use crate::scripts::catalog::Catalog;
use crate::scripts::runner::Runner;

pub const BASE_FILE: &str = "extension-grants.toml";

pub fn base_path() -> Option<PathBuf> {
    Some(crate::settings::path()?.parent()?.join(BASE_FILE))
}

pub fn storage_path() -> Option<PathBuf> {
    crate::store::data_dir().map(|dir| dir.join("storage"))
}

pub fn shared_storage() -> Option<Arc<dupin_storage::Storage>> {
    static STORAGE: OnceLock<Option<Arc<dupin_storage::Storage>>> = OnceLock::new();
    STORAGE
        .get_or_init(|| {
            let root = storage_path()?;
            let storage = match std::env::var_os(DEBUG_KEY_FILE_ENV).filter(|_| cfg!(debug_assertions)) {
                Some(path) => dupin_storage::Storage::new(root, dupin_storage::FileKey::new(path)),
                None if crate::recording::active() => {
                    dupin_storage::Storage::new(root, dupin_storage::MemoryKey::random())
                }
                #[cfg(target_os = "macos")]
                None => dupin_storage::Storage::new(root, crate::platform::keychain::KeychainKey),
                #[cfg(target_os = "linux")]
                None => {
                    let key = dupin_storage::FileKey::new(root.join("storage.key"));
                    dupin_storage::Storage::new(root, key)
                }
            };
            let storage = match crate::platform::machine::platform_uuid() {
                Some(uuid) => storage.with_hardware_id(uuid.as_bytes()),
                None => storage,
            };
            if crate::recording::active() {
                crate::clipboard::seed_fixture(&storage);
            }
            Some(Arc::new(storage))
        })
        .clone()
}

const MAX_GUEST_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

pub const DEBUG_KEY_FILE_ENV: &str = "DUPIN_DEBUG_STORAGE_KEY_FILE";

pub struct Platform {
    pub scripts: Arc<RwLock<Catalog>>,
    pub runner: Runner,
    #[cfg(target_os = "macos")]
    pub prompts: Prompts,
    #[cfg(target_os = "macos")]
    pub clipboard: Arc<RwLock<dupin_core::config::Clipboard>>,
    #[cfg(target_os = "macos")]
    pub front: Arc<crate::platform::window_management::Front>,
    pub calculator: crate::calculator::Calculator,
}

pub fn open(platform: Platform) -> Bridge {
    if cfg!(test) {
        return Bridge::new(
            Broker::new(Base::default(), Local::default()),
            None,
            Services::none(),
        );
    }
    if rune::tooling::is_headless() {
        let base = base_path().map(|path| Base::read(&path)).unwrap_or_default();
        if let Some(fixture) = super::fixtures::headless() {
            return Bridge::new(Broker::new(base, Local::default()), None, fixture.services());
        }
        let services = Services {
            #[cfg(target_os = "macos")]
            calendar: Box::new(Calendars(calendar::Calendar::new(
                crate::platform::EventStore::fixtures(),
            ))),
            #[cfg(target_os = "macos")]
            dictionary: fixed_dictionary(),
            calculator: Box::new(platform.calculator),
            storage: match crate::clipboard::headless_storage() {
                Some(storage) => Box::new(storage),
                None => Box::new(services::Unavailable(
                    "a headless run couldn't make scratch storage",
                )),
            },
            snippets: Box::new(crate::snippets::library()),
            ..Services::none()
        };
        let bridge = Bridge::new(Broker::new(base, Local::default()), None, services);
        bridge.set_os_access(OsPermission::Calendars, OsAccess::Allowed);
        return bridge;
    }
    let services = Services {
        http: Box::new(HttpService::new(HttpConfig {
            limits: Limits {
                max_response_bytes: MAX_GUEST_RESPONSE_BYTES,
                ..Limits::default()
            },
            ..HttpConfig::default()
        })),
        exec: Box::new(Programs {
            scripts: platform.scripts,
            runner: platform.runner,
        }),
        storage: match shared_storage() {
            Some(storage) => {
                let sync = crate::synced::ExtensionSync::new();
                let packages = Arc::new(
                    PackageStorage::new(storage)
                        .on_error(|namespace, error| {
                            crate::log::warn(&format!("extension storage {namespace}: {error}"));
                        })
                        .with_sync(sync.clone()),
                );
                sync.serve(&packages);
                Box::new(packages)
            }
            None => Box::new(services::Unavailable(
                "extension storage needs XDG_DATA_HOME or HOME",
            )),
        },
        calculator: Box::new(platform.calculator),
        snippets: Box::new(crate::snippets::library()),
        ..Services::none()
    };
    #[cfg(target_os = "macos")]
    let services = Services {
        clipboard: match crate::recording::active() {
            true => Box::new(services::Unavailable("a recording has no clipboard to watch")),
            false => Box::new(Pasteboard {
                settings: platform.clipboard,
                service: OnceLock::new(),
            }),
        },
        dictionary: Box::new(Dictionaries(dictionary::Dictionary::new(
            crate::platform::SystemDictionary::default(),
        ))),
        calendar: Box::new(Calendars(calendar::Calendar::new(
            match crate::recording::active() {
                true => crate::platform::EventStore::fixtures(),
                false => crate::platform::EventStore::new(platform.prompts.clone()),
            },
        ))),
        reminders: match crate::recording::active() {
            true => Box::new(services::Unavailable("a recording reads no reminders")),
            false => Box::new(Reminders(reminders::Service::new(
                crate::platform::ReminderStore::new(platform.prompts.clone()),
            ))),
        },
        windows: Box::new(Windows(windows::Service::new(
            crate::platform::window_management::Windows(platform.front.clone()),
        ))),
        context: Box::new(Context(context::Service::new(
            crate::platform::window_management::Context(platform.front),
        ))),
        apps: match crate::recording::active() {
            true => Box::new(services::Unavailable("a recording lists no running apps")),
            false => Box::new(RunningApps(apps::Service::new(
                crate::platform::running_apps::RunningApps,
            ))),
        },
        audio: match crate::recording::active() {
            true => Box::new(services::Unavailable("a recording lists no sound devices")),
            false => Box::new(audio::Service::new(crate::platform::audio::SoundDevices)),
        },
        contacts: match crate::recording::active() {
            true => Box::new(services::Unavailable("a recording reads no contacts")),
            false => Box::new(Contacts(contacts::Service::new(
                crate::platform::ContactStore::new(platform.prompts),
            ))),
        },
        bluetooth: match crate::recording::active() {
            true => Box::new(services::Unavailable("a recording lists no Bluetooth devices")),
            false => Box::new(PairedDevices(bluetooth::Service::new(
                crate::platform::bluetooth::PairedDevices,
            ))),
        },
        ..services
    };
    let bridge = match base_path() {
        Some(base) => Bridge::open(&base, Box::new(super::grants::Shared), services),
        None => Bridge::new(Broker::new(Base::default(), Local::unreadable()), None, services),
    };
    for problem in bridge.problems() {
        crate::log::warn(&format!("extension grants: {problem}"));
    }
    bridge
}

pub fn read_grants(bridge: &Bridge) {
    static READING: AtomicBool = AtomicBool::new(false);
    if bridge.grants_read() || READING.swap(true, Ordering::AcqRel) {
        return;
    }
    let reader = bridge.clone();
    let spawned = std::thread::Builder::new()
        .name("dupin-grants".into())
        .spawn(move || {
            reader.open_grants();
            for problem in reader.problems() {
                crate::log::warn(&format!("extension grants: {problem}"));
            }
            READING.store(false, Ordering::Release);
        });
    if let Err(error) = spawned {
        READING.store(false, Ordering::Release);
        crate::log::warn(&format!("couldn't start reading extension grants: {error}"));
    }
}

pub fn refresh_os_access(bridge: &Bridge, prompts: &Prompts) {
    bridge.reload();
    read_grants(bridge);
    if cfg!(test) || rune::tooling::is_headless() {
        return;
    }
    let recording = crate::recording::active();
    for permission in OsPermission::ALL {
        let access =
            recording_access(permission, recording).unwrap_or_else(|| os_access(permission, prompts));
        bridge.set_os_access(permission, access);
    }
}

fn recording_access(permission: OsPermission, recording: bool) -> Option<OsAccess> {
    (recording && permission == OsPermission::Calendars).then_some(OsAccess::Allowed)
}

pub fn os_access(permission: OsPermission, prompts: &Prompts) -> OsAccess {
    prompts
        .status(crate::platform::privacy::Permission::of(permission))
        .os_access()
}

pub fn request_accessibility() {
    if cfg!(test) || rune::tooling::is_headless() {
        return;
    }
    if crate::platform::privacy::Permission::Accessibility.status()
        == crate::platform::privacy::Access::NotDetermined
    {
        crate::platform::accessibility::request_once();
    }
}

#[cfg(target_os = "macos")]
pub fn request_bluetooth() {
    if cfg!(test) || rune::tooling::is_headless() {
        return;
    }
    crate::platform::bluetooth::request_access();
}

#[cfg(target_os = "linux")]
pub fn request_bluetooth() {}

#[cfg(target_os = "macos")]
fn encoded(value: impl serde::Serialize) -> Result<Value, Failure> {
    serde_json::to_value(value).map_err(|error| Failure::new("failed", error.to_string()))
}

#[cfg(target_os = "macos")]
struct Pasteboard {
    settings: Arc<RwLock<dupin_core::config::Clipboard>>,
    service: OnceLock<clipboard::Clipboard<crate::platform::clipboard::GeneralPasteboard>>,
}

#[cfg(target_os = "macos")]
impl Pasteboard {
    fn service(&self) -> &clipboard::Clipboard<crate::platform::clipboard::GeneralPasteboard> {
        self.service.get_or_init(|| {
            let settings = self.settings.clone();
            clipboard::Clipboard::new(
                crate::platform::clipboard::GeneralPasteboard::default(),
                move || {
                    let settings = settings.read().unwrap_or_else(|poisoned| poisoned.into_inner());
                    clipboard::Policy {
                        ignored_apps: settings.ignored_apps(),
                        max_text_bytes: settings.max_entry_bytes(),
                        max_image_bytes: settings.max_image_bytes(),
                    }
                },
            )
        })
    }
}

#[cfg(target_os = "macos")]
impl services::Clipboard for Pasteboard {
    fn read(&self) -> Result<Option<Value>, Failure> {
        let clip = self.service().read(Trigger::Activation).map_err(Failure::from)?;
        clip.map(|clip| encoded(clip.content)).transpose()
    }

    fn write_text(&self, text: &str) -> Result<(), Failure> {
        let content = clipboard::Write::text(text.to_owned()).map_err(Failure::from)?;
        self.service()
            .write(Trigger::Activation, &content)
            .map_err(Failure::from)
    }

    fn write_image(&self, image: clipboard::Image) -> Result<(), Failure> {
        self.service()
            .write(Trigger::Activation, &clipboard::Write::Image(image))
            .map_err(Failure::from)
    }

    fn write_files(&self, paths: &[PathBuf]) -> Result<(), Failure> {
        let content = clipboard::Write::copied_files(paths.to_vec()).map_err(Failure::from)?;
        self.service()
            .write(Trigger::Activation, &content)
            .map_err(Failure::from)
    }

    fn watch(&self, changed: Box<dyn Fn(Value) + Send + Sync>) -> Result<Subscription, Failure> {
        let watch = self
            .service()
            .watch(move |clip| {
                if let Ok(mut value) = serde_json::to_value(&clip.content) {
                    if let Some(source) = &clip.source {
                        value["source"] = source.clone().into();
                    }
                    changed(value);
                }
            })
            .map_err(Failure::from)?;
        Ok(Box::new(watch))
    }
}

#[cfg(target_os = "macos")]
struct Dictionaries(dictionary::Dictionary<crate::platform::SystemDictionary>);

#[cfg(target_os = "macos")]
fn fixed_dictionary() -> Box<dyn services::Dictionary> {
    Box::new(Dictionaries(dictionary::Dictionary::new(
        crate::platform::SystemDictionary::fixtures(),
    )))
}

#[cfg(target_os = "macos")]
impl services::Dictionary for Dictionaries {
    fn lookup(&self, word: &str) -> Result<Value, Failure> {
        let lookup = dictionary::Lookup::new(word, None).map_err(Failure::from)?;
        encoded(self.0.lookup(&lookup).map_err(Failure::from)?)
    }
}

#[cfg(target_os = "macos")]
struct Calendars(calendar::Calendar<crate::platform::EventStore>);

#[cfg(target_os = "macos")]
impl services::Calendar for Calendars {
    fn window(&self, from: i64, to: i64) -> Result<(u32, u32), Failure> {
        let query = calendar::Query::new(from, to, None, None, None).map_err(Failure::from)?;
        let bounds = self.0.days(&query).map_err(Failure::from)?;
        Ok((bounds.past_days, bounds.future_days))
    }

    fn events(&self, read: &services::EventsRead<'_>, scope: &Scope) -> Result<Value, Failure> {
        let query = calendar::Query::new(read.from, read.to, None, read.query, Some(read.limit))
            .map_err(Failure::from)?
            .ordered(read.order)
            .joinable(read.joinable);
        let bounds = calendar::Bounds::of(scope)
            .ok_or_else(|| Failure::new("failed", "the permit isn't for calendars"))?;
        encoded(self.0.events(&query, bounds).map_err(Failure::from)?)
    }
}

#[cfg(target_os = "macos")]
struct Reminders(reminders::Service<crate::platform::ReminderStore>);

#[cfg(target_os = "macos")]
impl services::Reminders for Reminders {
    fn list(
        &self,
        query: Option<&str>,
        completed_days: u32,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        let query = reminders::Query::new(query, completed_days, Some(limit)).map_err(Failure::from)?;
        encoded(self.0.list(&query, stop).map_err(Failure::from)?)
    }

    fn complete(&self, id: &str, authority: Authority<'_>) -> Result<bool, Failure> {
        self.0.complete(id, authority).map_err(Failure::from)
    }
}

#[cfg(target_os = "macos")]
struct Windows(windows::Service<crate::platform::window_management::Windows>);

#[cfg(target_os = "macos")]
impl services::Windows for Windows {
    fn displays(&self) -> Result<Value, Failure> {
        encoded(self.0.displays().map_err(Failure::from)?)
    }

    fn focused(&self) -> Result<Value, Failure> {
        encoded(self.0.focused().map_err(Failure::from)?)
    }

    fn set_frame(&self, frame: windows::Frame, authority: Authority<'_>) -> Result<Value, Failure> {
        encoded(self.0.set_frame(frame, authority).map_err(Failure::from)?)
    }
}

#[cfg(target_os = "macos")]
struct RunningApps(apps::Service<crate::platform::running_apps::RunningApps>);

#[cfg(target_os = "macos")]
impl services::Apps for RunningApps {
    fn running(&self) -> Result<Value, Failure> {
        encoded(self.0.running())
    }

    fn hide(&self, target: &apps::Target, authority: Authority<'_>) -> Result<Value, Failure> {
        encoded(self.0.hide(target, authority)?)
    }

    fn quit(&self, target: &apps::Target, force: bool, authority: Authority<'_>) -> Result<Value, Failure> {
        encoded(self.0.quit(target, force, authority)?)
    }
}

#[cfg(target_os = "macos")]
struct Contacts(contacts::Service<crate::platform::ContactStore>);

#[cfg(target_os = "macos")]
impl services::Contacts for Contacts {
    fn list(
        &self,
        start: &contacts::Start,
        limit: Option<usize>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        encoded(self.0.list(start, limit, stop)?)
    }

    fn get(&self, id: &str) -> Result<Value, Failure> {
        encoded(self.0.get(id)?)
    }
}

#[cfg(target_os = "macos")]
struct PairedDevices(bluetooth::Service<crate::platform::bluetooth::PairedDevices>);

#[cfg(target_os = "macos")]
impl services::Bluetooth for PairedDevices {
    fn devices(&self) -> Result<Value, Failure> {
        encoded(self.0.devices()?)
    }

    fn set_connected(
        &self,
        address: &bluetooth::Address,
        connect: bool,
        proceed: &mut dyn FnMut() -> Result<(), Failure>,
    ) -> Result<Value, Failure> {
        encoded(self.0.set_connected(address, connect, proceed)?)
    }
}

#[cfg(target_os = "macos")]
struct Context(context::Service<crate::platform::window_management::Context>);

#[cfg(target_os = "macos")]
impl services::Context for Context {
    fn frontmost(&self) -> Result<Value, Failure> {
        encoded(self.0.frontmost())
    }

    fn document(&self) -> Result<Value, Failure> {
        encoded(self.0.document())
    }
}

struct Programs {
    scripts: Arc<RwLock<Catalog>>,
    runner: Runner,
}

struct Lookup<'a>(&'a RwLock<Catalog>);

impl exec::Scripts for Lookup<'_> {
    fn resolve(&self, name: &str, args: &[String]) -> Result<PathBuf, String> {
        let catalog = self.0.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        exec::Scripts::resolve(&*catalog, name, args)
    }
}

impl services::Exec for Programs {
    fn run(
        &self,
        profile: &exec::Profile,
        values: &BTreeMap<String, exec::Value>,
        cancel: &AtomicBool,
    ) -> Result<exec::Outcome, exec::ExecError> {
        exec::run(profile, values, &Lookup(&self.scripts), &self.runner, cancel)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use dupin_js_runtime::{ActionEffect, PageContext};
    use serde_json::json;

    use super::*;
    use crate::extensions::{ACTION_DEADLINE, load_folder};

    #[test]
    fn processes_signal_only_the_process_the_row_showed() {
        dupin_extension_host::skip_inside_a_sandbox!();
        let home = tempfile::tempdir().unwrap();
        let services = Services {
            exec: Box::new(Programs {
                scripts: Arc::new(RwLock::new(Catalog::default())),
                runner: Runner::new(home.path().to_owned(), Arc::new(|_, _| {})),
            }),
            ..Services::none()
        };
        let bridge = Bridge::new(Broker::new(Base::default(), Local::default()), None, services);
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/proc");
        let extension = load_folder(&folder).unwrap();
        let _ = bridge.install(
            &extension.package,
            extension.revision.clone(),
            extension.capabilities.clone(),
        );
        bridge.set_enabled(&extension.package, true).unwrap();
        for entry in bridge.scopes(&extension.package) {
            bridge
                .allow(&extension.package, &extension.revision, &entry.scope, None)
                .unwrap();
        }
        let act = |name: &str, data: serde_json::Value| {
            let call = bridge.call(&extension.package, Trigger::Activation);
            let acted = extension
                .act(
                    name,
                    &data,
                    &PageContext::default(),
                    crate::extensions::deadline_in(ACTION_DEADLINE),
                    &call.services,
                )
                .unwrap();
            match acted.effect {
                Some(ActionEffect::Toast { text }) => text,
                other => panic!("{other:?}"),
            }
        };

        let mut child = dupin_spawn::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let pid = child.id();
        assert_eq!(
            act(
                "terminate",
                json!({ "pid": pid, "name": "sleep", "path": "/bin/cat" })
            ),
            format!("PID {pid} now belongs to another program, so Dupin left it alone")
        );
        assert_eq!(
            act(
                "terminate",
                json!({ "pid": 1, "name": "launchd", "path": "/sbin/launchd" })
            ),
            "Dupin doesn't signal launchd"
        );
        let dupin = json!({
            "pid": std::process::id(),
            "name": "dupin",
            "path": "/Applications/Dupin.app/Contents/MacOS/dupin",
        });
        assert_eq!(act("forceQuit", dupin), "Dupin doesn't signal dupin");
        assert!(child.try_wait().unwrap().is_none(), "nothing was stopped yet");
        assert_eq!(
            act(
                "terminate",
                json!({ "pid": pid, "name": "sleep", "path": "/bin/sleep" })
            ),
            format!("Asked sleep ({pid}) to quit")
        );
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
        assert_eq!(
            act(
                "terminate",
                json!({ "pid": pid, "name": "sleep", "path": "/bin/sleep" })
            ),
            format!("sleep ({pid}) has already ended")
        );
    }

    #[test]
    fn a_recording_reports_calendar_access_of_its_own_and_nothing_else() {
        assert_eq!(
            recording_access(OsPermission::Calendars, true),
            Some(OsAccess::Allowed)
        );
        assert_eq!(recording_access(OsPermission::Calendars, false), None);
        for permission in OsPermission::ALL {
            if permission != OsPermission::Calendars {
                assert_eq!(recording_access(permission, true), None, "{permission:?}");
            }
        }
    }
}
