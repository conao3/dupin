use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use dupin_broker::PackageId;
use dupin_storage::{Error, Limits, Store, Sweeper};
use sha2::{Digest, Sha256};

use crate::services::Failure;

const NAMESPACE_PREFIX: &str = "ext-";
const MAX_QUOTA_BYTES: u64 = 64 * 1024 * 1024;
const MAX_RETENTION_DAYS: u32 = 3650;
const MAX_ENTRIES: usize = 10_000;
pub(crate) const MAX_ITEM_BYTES: u64 = 1024 * 1024;
const MAX_STORED_ITEM_BYTES: u64 =
    MAX_ITEM_BYTES + dupin_host_services::clipboard::MAX_WATCHED_IMAGE_BYTES as u64;
const SWEEP_EVERY: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Origin {
    #[default]
    User,
    Bundled,
}

pub fn namespace(package: &PackageId, origin: Origin) -> String {
    let tag = match origin {
        Origin::User => "u",
        Origin::Bundled => "b",
    };
    let mut hash = Sha256::new();
    hash.update(b"dupin extension storage\0");
    hash.update(tag.as_bytes());
    hash.update(b"\0");
    hash.update(package.as_str().as_bytes());
    let digest = hash.finalize();
    let hex: String = digest[..20].iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{NAMESPACE_PREFIX}{tag}-{hex}")
}

pub fn synced_namespace(source: &str, package: &PackageId) -> String {
    let mut hash = Sha256::new();
    hash.update(b"dupin extension sync\0");
    hash.update(source.as_bytes());
    hash.update(b"\0");
    hash.update(package.as_str().as_bytes());
    let digest = hash.finalize();
    let hex: String = digest[..20].iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{NAMESPACE_PREFIX}s-{hex}")
}

pub(crate) fn limits(quota_bytes: u64, retention_days: Option<u32>) -> Limits {
    let quota = quota_bytes.clamp(1, MAX_QUOTA_BYTES);
    Limits {
        max_age: retention_days.map(|days| DAY * days.clamp(1, MAX_RETENTION_DAYS)),
        max_entries: MAX_ENTRIES,
        max_total_bytes: quota,
        max_item_bytes: quota.min(MAX_STORED_ITEM_BYTES),
    }
}

type ErrorSink = Arc<dyn Fn(&str, &Error) + Send + Sync>;

pub struct Namespace {
    store: RwLock<Option<Arc<Store>>>,
}

impl Namespace {
    pub fn with<R>(&self, op: impl FnOnce(&Store) -> Result<R, Error>) -> Result<R, Failure> {
        let store = self.store.read().unwrap_or_else(PoisonError::into_inner);
        let store = store
            .as_ref()
            .ok_or_else(|| Failure::new("unavailable", "the package's stored data was deleted"))?;
        op(store).map_err(failure)
    }
}

pub trait SyncHost: Send + Sync {
    fn synced_name(&self, package: &crate::PackageId) -> Option<String>;
    fn open(
        &self,
        storage: &dupin_storage::Storage,
        namespace: &str,
        synced: &str,
        limits: Limits,
    ) -> Option<Result<Store, Error>>;
    fn opened(&self, namespace: &str, synced: &str, store: &Arc<Store>);
    fn left(&self, synced: &str);
}

pub struct PackageStorage {
    storage: Arc<dupin_storage::Storage>,
    open: Mutex<HashMap<String, Opened>>,
    on_error: ErrorSink,
    sync: Option<Arc<dyn SyncHost>>,
}

struct Opened {
    namespace: Arc<Namespace>,
    limits: Limits,
    sweeper: Sweeper,
    synced: Option<String>,
}

impl PackageStorage {
    pub fn new(storage: impl Into<Arc<dupin_storage::Storage>>) -> Self {
        Self {
            storage: storage.into(),
            open: Mutex::default(),
            on_error: Arc::new(|_, _| {}),
            sync: None,
        }
    }

    pub fn with_sync(mut self, host: Arc<dyn SyncHost>) -> Self {
        self.sync = Some(host);
        self
    }

    pub fn reopen(&self, namespace: &str) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(opened) = open.remove(namespace) {
            drop(opened.sweeper);
            drop(
                opened
                    .namespace
                    .store
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take(),
            );
        }
    }

    pub fn reopen_synced(&self) {
        let names: Vec<String> = self
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(_, opened)| opened.synced.is_some())
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            self.reopen(&name);
        }
    }

    fn open_store(
        &self,
        namespace: &str,
        limits: Limits,
        synced: Option<&str>,
    ) -> Result<(Arc<Store>, Option<String>), Failure> {
        if let (Some(host), Some(synced)) = (&self.sync, synced)
            && let Some(opened) = host.open(&self.storage, namespace, synced, limits)
        {
            let store = Arc::new(opened.map_err(failure)?);
            host.opened(namespace, synced, &store);
            return Ok((store, Some(synced.to_owned())));
        }
        let store = Arc::new(self.storage.open(namespace, limits).map_err(failure)?);
        Ok((store, synced.map(str::to_owned)))
    }

    pub fn on_error(mut self, report: impl Fn(&str, &Error) + Send + Sync + 'static) -> Self {
        self.on_error = Arc::new(report);
        self
    }
}

impl crate::services::Storage for PackageStorage {
    fn synced_name(&self, package: &crate::PackageId) -> Option<String> {
        self.sync.as_ref()?.synced_name(package)
    }

    fn open(&self, namespace: &str, limits: Limits, synced: Option<&str>) -> Result<Arc<Namespace>, Failure> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let wants = synced.filter(|_| self.sync.is_some());
        if let Some(opened) = open.get(namespace)
            && opened.synced.as_deref() != wants
        {
            let Opened {
                namespace: held,
                sweeper,
                synced: was,
                ..
            } = open.remove(namespace).expect("present above");
            drop(sweeper);
            let mut store = held.store.write().unwrap_or_else(PoisonError::into_inner);
            drop(store.take());
            if let (Some(host), Some(was), None) = (&self.sync, was, wants) {
                host.left(&was);
            }
            let (reopened, now) = self.open_store(namespace, limits, wants)?;
            *store = Some(reopened.clone());
            drop(store);
            let (on_error, name) = (self.on_error.clone(), namespace.to_owned());
            let sweeper = Sweeper::spawn(&reopened, SWEEP_EVERY, move |error| on_error(&name, error))
                .map_err(|error| failure(Error::Io(error)))?;
            open.insert(
                namespace.to_owned(),
                Opened {
                    namespace: held.clone(),
                    limits,
                    sweeper,
                    synced: now,
                },
            );
            return Ok(held);
        }
        if let Some(opened) = open.get_mut(namespace) {
            if opened.limits != limits {
                opened.namespace.with(|store| store.set_limits(limits))?;
                opened.limits = limits;
            } else {
                opened.namespace.with(Store::sweep)?;
            }
            return Ok(opened.namespace.clone());
        }
        let (store, now) = self.open_store(namespace, limits, wants)?;
        let (on_error, name) = (self.on_error.clone(), namespace.to_owned());
        let sweeper = Sweeper::spawn(&store, SWEEP_EVERY, move |error| on_error(&name, error))
            .map_err(|error| failure(Error::Io(error)))?;
        let opened = Arc::new(Namespace {
            store: RwLock::new(Some(store)),
        });
        open.insert(
            namespace.to_owned(),
            Opened {
                namespace: opened.clone(),
                limits,
                sweeper,
                synced: now,
            },
        );
        Ok(opened)
    }

    fn discard(&self, namespace: &str) -> Result<(), Failure> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Opened {
            namespace: opened,
            sweeper,
            ..
        }) = open.remove(namespace)
        {
            drop(sweeper);
            drop(
                opened
                    .store
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take(),
            );
        }
        let deleted = self.storage.discard(namespace).map_err(failure);
        drop(open);
        deleted
    }
}

fn failure(error: Error) -> Failure {
    let code = match &error {
        Error::QuotaExceeded { .. } | Error::TooLarge { .. } => "quota-exceeded",
        Error::TooManyBlobs { .. } => "too-large",
        Error::NotFound | Error::Corrupt(_) => "not-found",
        Error::Key(_) | Error::WrongKey | Error::NewerFormat | Error::Busy => "unavailable",
        Error::Io(_) | Error::InvalidNamespace(_) | Error::InvalidLimits(_) | Error::Json(_) => "failed",
    };
    Failure::new(code, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespaces_are_file_names_apart_per_package_and_origin() {
        let weather = PackageId::new("weather").unwrap();
        let local = PackageId::new("local:/Users/me/My Extension/Ünïcode").unwrap();
        let names = [
            namespace(&weather, Origin::User),
            namespace(&weather, Origin::Bundled),
            namespace(&local, Origin::User),
            namespace(&local, Origin::Bundled),
        ];
        for (index, name) in names.iter().enumerate() {
            assert!(name.starts_with(NAMESPACE_PREFIX), "{name}");
            assert!(name.len() <= 64, "{name}");
            assert!(
                name.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
                "{name}"
            );
            assert!(!names[..index].contains(name), "{name} collides");
        }
        assert_eq!(names[0], namespace(&weather, Origin::User), "stable");
    }

    #[test]
    fn limits_follow_the_declaration_within_dupins_maxima() {
        assert_eq!(
            limits(1024, Some(30)),
            Limits {
                max_age: Some(DAY * 30),
                max_entries: MAX_ENTRIES,
                max_total_bytes: 1024,
                max_item_bytes: 1024,
            }
        );
        let widest = limits(u64::MAX, Some(u32::MAX));
        assert_eq!(widest.max_total_bytes, MAX_QUOTA_BYTES);
        assert_eq!(widest.max_item_bytes, MAX_STORED_ITEM_BYTES);
        assert_eq!(widest.max_age, Some(DAY * MAX_RETENTION_DAYS));
        assert_eq!(limits(0, None).max_total_bytes, 1);
        assert_eq!(limits(0, None).max_age, None);
    }

    fn package_storage(dir: &std::path::Path) -> Arc<PackageStorage> {
        Arc::new(PackageStorage::new(dupin_storage::Storage::new(
            dir,
            dupin_storage::MemoryKey::random(),
        )))
    }

    fn record(text: &str) -> dupin_storage::NewRecord {
        dupin_storage::NewRecord {
            data: serde_json::json!(text),
            blobs: Vec::new(),
        }
    }

    #[test]
    fn deleting_waits_for_a_running_write_and_removes_what_it_wrote() {
        use crate::services::Storage as _;
        let dir = tempfile::tempdir().unwrap();
        let storage = package_storage(dir.path());
        let name = namespace(&PackageId::new("notes").unwrap(), Origin::User);
        let opened = storage.open(&name, limits(1024, None), None).unwrap();

        let (started, wait_started) = std::sync::mpsc::channel();
        let (go, wait_go) = std::sync::mpsc::channel::<()>();
        let writer = std::thread::spawn({
            let opened = opened.clone();
            move || {
                opened.with(|store| {
                    started.send(()).unwrap();
                    wait_go.recv().unwrap();
                    store.put_within_limits(record("written while deleting"))
                })
            }
        });
        wait_started.recv().unwrap();
        let deleter = std::thread::spawn({
            let (storage, name) = (storage.clone(), name.clone());
            move || storage.discard(&name)
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(!deleter.is_finished(), "the deletion waits for the write");
        go.send(()).unwrap();
        writer.join().unwrap().unwrap();
        deleter.join().unwrap().unwrap();
        assert!(
            !dir.path().join(&name).exists(),
            "the write went with the namespace"
        );
    }

    #[test]
    fn a_namespace_opened_before_its_deletion_refuses_later_calls() {
        use crate::services::Storage as _;
        let dir = tempfile::tempdir().unwrap();
        let storage = package_storage(dir.path());
        let name = namespace(&PackageId::new("notes").unwrap(), Origin::User);
        let stale = storage.open(&name, limits(1024, None), None).unwrap();
        stale
            .with(|store| store.put_within_limits(record("old")))
            .unwrap();

        storage.discard(&name).unwrap();
        assert!(!dir.path().join(&name).exists());
        let refused = stale
            .with(|store| store.put_within_limits(record("late")))
            .unwrap_err();
        assert_eq!(refused.code, "unavailable");
        assert!(!dir.path().join(&name).exists(), "nothing was written");

        let fresh = storage.open(&name, limits(1024, None), None).unwrap();
        assert_eq!(fresh.with(|store| Ok(store.usage().entries)).unwrap(), 0);
    }

    struct FakeSync {
        on: std::sync::atomic::AtomicBool,
        vault: dupin_storage::VaultKey,
        log: Mutex<Vec<String>>,
    }

    impl SyncHost for FakeSync {
        fn synced_name(&self, _package: &crate::PackageId) -> Option<String> {
            Some("ext-s-portable".into())
        }

        fn open(
            &self,
            storage: &dupin_storage::Storage,
            namespace: &str,
            synced: &str,
            limits: Limits,
        ) -> Option<Result<Store, Error>> {
            self.on
                .load(std::sync::atomic::Ordering::SeqCst)
                .then(|| storage.open_synced_as(namespace, synced, limits, &self.vault))
        }

        fn opened(&self, _namespace: &str, synced: &str, _store: &Arc<Store>) {
            self.log.lock().unwrap().push(format!("opened {synced}"));
        }

        fn left(&self, synced: &str) {
            self.log.lock().unwrap().push(format!("left {synced}"));
        }
    }

    #[test]
    fn a_granted_namespace_syncs_while_sync_is_on_and_leaves_when_revoked() {
        use crate::services::Storage as _;
        let dir = tempfile::tempdir().unwrap();
        let vault =
            dupin_storage::VaultKey::new([4; 16], 1, dupin_storage::DataKey::generate().unwrap()).unwrap();
        let host = Arc::new(FakeSync {
            on: std::sync::atomic::AtomicBool::new(false),
            vault: vault.clone(),
            log: Mutex::default(),
        });
        let storage = Arc::new(
            PackageStorage::new(dupin_storage::Storage::new(
                dir.path(),
                dupin_storage::MemoryKey::random(),
            ))
            .with_sync(host.clone()),
        );
        let name = "ext-u-local".to_owned();
        let local_id = |namespace: &Arc<Namespace>| namespace.with(|store| Ok(store.namespace_id())).unwrap();

        let granted = storage
            .open(&name, limits(1024, None), Some("ext-s-portable"))
            .unwrap();
        granted.with(|store| store.upsert("k", record("kept"))).unwrap();
        assert_ne!(
            local_id(&granted),
            vault.namespace_id("ext-s-portable"),
            "sync is off"
        );
        assert!(host.log.lock().unwrap().is_empty());

        host.on.store(true, std::sync::atomic::Ordering::SeqCst);
        storage.reopen_synced();
        let synced = storage
            .open(&name, limits(1024, None), Some("ext-s-portable"))
            .unwrap();
        assert_eq!(local_id(&synced), vault.namespace_id("ext-s-portable"));
        assert_eq!(
            synced.with(|store| Ok(store.usage().entries)).unwrap(),
            1,
            "re-sealed, not lost"
        );

        let revoked = storage.open(&name, limits(1024, None), None).unwrap();
        assert_ne!(local_id(&revoked), vault.namespace_id("ext-s-portable"));
        assert_eq!(
            *host.log.lock().unwrap(),
            ["opened ext-s-portable", "left ext-s-portable"]
        );
    }
}
