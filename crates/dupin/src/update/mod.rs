use dupin_spawn::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use rune::AppHandle;
use serde::Deserialize;

use crate::prefs::Prefs;
use crate::ui::Ui;

mod bundle;
mod status;

pub(crate) use bundle::developer_id_requirement;
use bundle::{Installed, Method, Staged, remove_beside};
pub use status::Status;

const FIRST_CHECK: Duration = Duration::from_secs(60);
const INTERVAL: Duration = Duration::from_hours(6);

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Feed {
    pub version: String,
    pub build: u64,
    pub url: String,
    pub sha256: String,
}

impl Feed {
    fn parse(json: &str) -> Result<Feed, String> {
        serde_json::from_str(json).map_err(|e| format!("the update feed is invalid: {e}"))
    }
}

fn is_web_page(unsigned_url: &str) -> bool {
    unsigned_url.starts_with("https://")
}

fn off_by_env() -> bool {
    std::env::var_os("DUPIN_DISABLE_UPDATES").is_some_and(|v| v == "1")
}

enum Found {
    Staged(Staged),
    Download { version: String, url: String },
}

#[derive(Debug)]
enum Staging {
    Empty,
    Ready(Staged),
    TakenForSwap,
}

#[derive(Clone)]
pub struct Updater {
    shared: Arc<Shared>,
}

struct Shared {
    enabled: AtomicBool,
    available: bool,
    download_only: bool,
    version: String,
    inner: Mutex<Inner>,
    wake: Mutex<bool>,
    signal: Condvar,
    prefs: AppHandle<Prefs>,
}

struct Inner {
    status: Status,
    staging: Staging,
    finished: u64,
}

impl Updater {
    pub fn start(enabled: bool, panel: AppHandle<Ui>, prefs: AppHandle<Prefs>) -> Updater {
        let installed = if off_by_env() {
            Ok(None)
        } else {
            Installed::current().inspect_err(|e| crate::log::warn(&format!("updates are off: {e}")))
        };
        let installed = installed.ok().flatten();
        let download_only = installed
            .as_ref()
            .is_some_and(|i| i.method == Method::DownloadOnly);
        let updater = Updater {
            shared: Arc::new(Shared {
                enabled: AtomicBool::new(enabled),
                available: has_feed(),
                download_only,
                version: crate::platform::bundle::info_string("CFBundleShortVersionString")
                    .unwrap_or_default(),
                inner: Mutex::new(Inner {
                    status: if installed.is_some() {
                        Status::Idle
                    } else {
                        Status::Off
                    },
                    staging: Staging::Empty,
                    finished: 0,
                }),
                wake: Mutex::new(false),
                signal: Condvar::new(),
                prefs,
            }),
        };
        let Some(installed) = installed else {
            return updater;
        };
        match installed.method {
            Method::Install => remove_beside(&installed.bundle),
            Method::DownloadOnly => crate::log::warn(&format!(
                "updates are download only: {} can't be replaced in place",
                installed.bundle.display()
            )),
        }
        let shared = updater.shared.clone();
        std::thread::Builder::new()
            .name("dupin-update".into())
            .spawn(move || run(&shared, &installed, &panel))
            .expect("spawn updater");
        updater
    }

    pub fn available(&self) -> bool {
        self.shared.available
    }

    pub fn version(&self) -> &str {
        &self.shared.version
    }

    pub fn status(&self) -> Status {
        self.shared.lock().status.clone()
    }

    pub fn download_only(&self) -> bool {
        self.shared.download_only
    }

    pub fn set_enabled(&self, enabled: bool) {
        let was = self.shared.enabled.swap(enabled, Ordering::Relaxed);
        if enabled && !was {
            self.check_now();
        }
    }

    pub fn check_and_wait(&self, limit: Duration) -> Option<Status> {
        if !self.status().can_check() {
            return None;
        }
        let before = self.shared.lock().finished;
        self.check_now();
        let deadline = std::time::Instant::now() + limit;
        while std::time::Instant::now() < deadline {
            if self.shared.lock().finished > before {
                return Some(self.status());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    pub fn check_now(&self) {
        if !self.status().can_check() {
            return;
        }
        *self.shared.wake.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.shared.signal.notify_all();
    }

    pub fn open_download(&self) {
        let Status::Download { url } = self.status() else {
            return;
        };
        if !is_web_page(&url) {
            return crate::log::warn(&format!("not opening the update download {url}"));
        }
        if let Err(e) = Command::new("/usr/bin/open").arg(&url).spawn() {
            crate::log::warn(&format!("couldn't open {url}: {e}"));
        }
    }

    pub fn install_staged(&self) -> Result<bool, String> {
        let Some(staged) = self.take_staged() else {
            return Ok(false);
        };
        match staged.swap() {
            Ok(()) => Ok(true),
            Err(e) => {
                let e = format!("couldn't install Dupin {}: {e}", staged.version);
                self.shared.lock().staging = Staging::Empty;
                self.shared.set_status(Status::Failed(e.clone()));
                Err(e)
            }
        }
    }

    pub fn install_on_quit(&self) {
        let Some(staged) = self.take_staged() else { return };
        if let Err(e) = staged.swap() {
            crate::log::warn(&format!("couldn't install Dupin {} at quit: {e}", staged.version));
        }
    }

    fn take_staged(&self) -> Option<Staged> {
        let mut inner = self.shared.lock();
        match std::mem::replace(&mut inner.staging, Staging::TakenForSwap) {
            Staging::Ready(staged) => Some(staged),
            other => {
                inner.staging = other;
                None
            }
        }
    }
}

pub fn offered() -> bool {
    has_feed() && !off_by_env()
}

pub fn has_feed() -> bool {
    crate::platform::bundle::info_string("DupinUpdateFeed").is_some()
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_status(&self, status: Status) {
        self.lock().status = status;
        self.prefs.update(|_, _| {});
    }

    fn wait(&self, delay: Duration) -> bool {
        let deadline = SystemTime::now() + delay;
        let mut asked = self.wake.lock().unwrap_or_else(|e| e.into_inner());
        while !*asked {
            let wait = crate::wall_clock::wait_slice(deadline, SystemTime::now());
            if wait.is_zero() {
                break;
            }
            asked = self
                .signal
                .wait_timeout(asked, wait)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        std::mem::take(&mut *asked)
    }
}

fn run(shared: &Shared, installed: &Installed, panel: &AppHandle<Ui>) {
    let mut asked = shared.wait(FIRST_CHECK);
    let mut announced = None;
    loop {
        let idle = match shared.lock().staging {
            Staging::TakenForSwap => return,
            Staging::Ready(_) => false,
            Staging::Empty => true,
        };
        if idle && (asked || shared.enabled.load(Ordering::Relaxed)) {
            shared.set_status(Status::Checking);
            match check(shared, installed) {
                Ok(Some(Found::Staged(staged))) => adopt(shared, staged, panel),
                Ok(Some(Found::Download { version, url })) => {
                    if announced.as_ref() != Some(&version) {
                        crate::log::warn(&format!("Dupin {version} is available: {url}"));
                        announced = Some(version);
                    }
                    shared.set_status(Status::Download { url });
                }
                Ok(None) => shared.set_status(Status::Current),
                Err(e) => {
                    crate::log::warn(&format!("couldn't update: {e}"));
                    shared.set_status(Status::Failed(e));
                }
            }
            shared.lock().finished += 1;
        }
        asked = shared.wait(INTERVAL);
    }
}

fn adopt(shared: &Shared, staged: Staged, panel: &AppHandle<Ui>) {
    let mut inner = shared.lock();
    if matches!(inner.staging, Staging::TakenForSwap) {
        drop(inner);
        staged.discard();
        return;
    }
    crate::log::warn(&format!("Dupin {} is ready to install", staged.version));
    inner.status = Status::Ready(staged.version.clone());
    inner.staging = Staging::Ready(staged);
    drop(inner);
    shared.prefs.update(|_, _| {});
    panel.update(|s, tx| s.updated(tx));
}

fn check(shared: &Shared, installed: &Installed) -> Result<Option<Found>, String> {
    let feed = installed.fetch_feed()?;
    if feed.build <= installed.build {
        return Ok(None);
    }
    Ok(Some(match installed.method {
        Method::Install => {
            shared.set_status(Status::Downloading);
            Found::Staged(installed.stage(&feed)?)
        }
        Method::DownloadOnly => Found::Download {
            version: feed.version,
            url: feed.url,
        },
    }))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::bundle::tests::{bundle, marker, temporary};
    use super::*;

    #[test]
    fn reads_the_feed() {
        let feed = Feed::parse(
            r#"{"version":"0.2.0","build":42,"url":"https://example.com/Dupin.zip","sha256":"ab"}"#,
        )
        .unwrap();
        assert_eq!(
            feed,
            Feed {
                version: "0.2.0".into(),
                build: 42,
                url: "https://example.com/Dupin.zip".into(),
                sha256: "ab".into(),
            }
        );
    }

    #[test]
    fn rejects_a_feed_without_a_checksum() {
        assert!(Feed::parse(r#"{"version":"0.2.0","build":42,"url":"u"}"#).is_err());
    }

    fn staged_updater(staged: Staged) -> Updater {
        let prefs: AppHandle<Prefs> = rune::App::new(rune::AppSpec::new(
            "test",
            (1.0, 1.0),
            || unreachable!(),
            |_, _| rune::el(),
        ))
        .handle();
        Updater {
            shared: Arc::new(Shared {
                enabled: AtomicBool::new(false),
                available: false,
                download_only: false,
                version: "test".into(),
                inner: Mutex::new(Inner {
                    status: Status::Ready(staged.version.clone()),
                    staging: Staging::Ready(staged),
                    finished: 0,
                }),
                wake: Mutex::new(false),
                signal: Condvar::new(),
                prefs,
            }),
        }
    }

    #[test]
    fn installing_a_staged_update_only_swaps_once_and_returns_to_the_caller() {
        let root = temporary("install-staged");
        let installed = root.join("Dupin.app");
        let update = root.join("update/Dupin.app");
        bundle(&installed, "old");
        bundle(&update, "new");
        let updater = staged_updater(Staged {
            update: update.clone(),
            installed: installed.clone(),
            version: "next".into(),
        });

        assert_eq!(updater.install_staged(), Ok(true));
        assert_matches!(updater.shared.lock().staging, Staging::TakenForSwap);
        assert_eq!(marker(&installed), "new");
        assert_eq!(marker(&update), "old");
        assert_eq!(updater.install_staged(), Ok(false));
        assert_eq!(marker(&installed), "new");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_install_reports_failure_without_applying_or_relaunching() {
        let root = temporary("install-failed");
        let installed = root.join("Dupin.app");
        bundle(&installed, "old");
        let updater = staged_updater(Staged {
            update: root.join("missing.app"),
            installed: installed.clone(),
            version: "next".into(),
        });

        assert!(updater.install_staged().is_err());
        assert_matches!(updater.shared.lock().staging, Staging::Empty);
        assert_matches!(updater.status(), Status::Failed(_));
        assert_eq!(marker(&installed), "old");
        std::fs::remove_dir_all(root).unwrap();
    }
}
