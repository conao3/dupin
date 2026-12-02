use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};

use dupin_storage::{Error, Limits, Storage, Store, VaultKey};
use dupin_sync::Mode;

pub const SYNCED: &[(&str, Mode)] = &[
    ("usage", Mode::PerDevice),
    (crate::snippets::NAMESPACE, Mode::Lww),
    (crate::settings::overlay::SHARED, Mode::Lww),
];

type Callback = Arc<dyn Fn() + Send + Sync>;

struct Owner {
    name: String,
    mode: Mode,
    store: Weak<Store>,
    reopen: Callback,
    changed: Callback,
}

#[derive(Default)]
pub struct Hub {
    vault: RwLock<Option<VaultKey>>,
    extensions: std::sync::OnceLock<Weak<dupin_extension_bridge::PackageStorage>>,
    owners: Mutex<Vec<Owner>>,
    leaving: Mutex<Vec<String>>,
    switches: RwLock<Option<dupin_core::config::Sync>>,
}

pub fn hub() -> &'static Hub {
    launcher_wide!(Hub, Hub::default())
}

pub fn open(storage: &Storage, name: &str, limits: Limits) -> Result<Arc<Store>, Error> {
    hub().open(storage, name, limits)
}

pub fn register(
    name: &'static str,
    store: &Arc<Store>,
    reopen: impl Fn() + Send + Sync + 'static,
    changed: impl Fn() + Send + Sync + 'static,
) {
    hub().register(name, store, reopen, changed);
}

fn mode(name: &str) -> Option<Mode> {
    SYNCED
        .iter()
        .find(|(synced, _)| *synced == name)
        .map(|(_, mode)| *mode)
}

impl Hub {
    pub fn set_switches(&self, switches: dupin_core::config::Sync) {
        *self.switches.write().unwrap_or_else(PoisonError::into_inner) = Some(switches);
    }

    fn switched_on(&self, name: &str) -> bool {
        self.switches
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_none_or(|switches| switches.includes(name))
    }

    pub fn open(&self, storage: &Storage, name: &str, limits: Limits) -> Result<Arc<Store>, Error> {
        let vault = self.vault();
        let store = match vault.filter(|_| mode(name).is_some() && self.switched_on(name)) {
            Some(vault) => storage.open_synced(name, limits, &vault)?,
            None => storage.open(name, limits)?,
        };
        Ok(Arc::new(store))
    }

    pub fn register(
        &self,
        name: &'static str,
        store: &Arc<Store>,
        reopen: impl Fn() + Send + Sync + 'static,
        changed: impl Fn() + Send + Sync + 'static,
    ) {
        let Some(mode) = mode(name) else {
            return;
        };
        self.register_as(name.to_owned(), mode, store, reopen, changed);
    }

    fn register_extension(
        &self,
        name: String,
        store: &Arc<Store>,
        reopen: impl Fn() + Send + Sync + 'static,
    ) {
        self.leaving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|leaving| *leaving != name);
        self.register_as(name, Mode::Lww, store, reopen, || {});
    }

    fn leave_extension(&self, name: &str) {
        let mut leaving = self.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        if !leaving.iter().any(|known| known == name) {
            leaving.push(name.to_owned());
        }
    }

    pub fn leaving_extensions(&self) -> Vec<String> {
        self.leaving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn left_extension(&self, name: &str) {
        self.leaving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|leaving| leaving != name);
    }

    fn register_as(
        &self,
        name: String,
        mode: Mode,
        store: &Arc<Store>,
        reopen: impl Fn() + Send + Sync + 'static,
        changed: impl Fn() + Send + Sync + 'static,
    ) {
        let mut owners = self.owners.lock().unwrap_or_else(PoisonError::into_inner);
        owners.retain(|owner| owner.name != name && owner.store.strong_count() > 0);
        owners.push(Owner {
            name,
            mode,
            store: Arc::downgrade(store),
            reopen: Arc::new(reopen),
            changed: Arc::new(changed),
        });
    }

    pub fn set_vault(&self, vault: Option<VaultKey>) {
        *self.vault.write().unwrap_or_else(PoisonError::into_inner) = vault;
        let reopen: Vec<Callback> = self
            .owners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|owner| owner.store.strong_count() > 0)
            .map(|owner| owner.reopen.clone())
            .collect();
        for reopen in reopen {
            reopen();
        }
        if let Some(packages) = self.extensions.get().and_then(Weak::upgrade) {
            packages.reopen_synced();
        }
    }

    pub fn open_stores(&self) -> Vec<(String, Mode, Arc<Store>)> {
        self.owners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(|owner| Some((owner.name.clone(), owner.mode, owner.store.upgrade()?)))
            .collect()
    }

    fn vault(&self) -> Option<VaultKey> {
        self.vault.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn changed(&self, name: &str) {
        let callbacks: Vec<Callback> = self
            .owners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|owner| owner.name == name && owner.store.strong_count() > 0)
            .map(|owner| owner.changed.clone())
            .collect();
        for callback in callbacks {
            callback();
        }
    }
}

pub struct ExtensionSync {
    hub: &'static Hub,
    packages: std::sync::OnceLock<Weak<dupin_extension_bridge::PackageStorage>>,
}

impl ExtensionSync {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            hub: hub(),
            packages: std::sync::OnceLock::new(),
        })
    }

    pub fn serve(&self, packages: &Arc<dupin_extension_bridge::PackageStorage>) {
        let _ = self.packages.set(Arc::downgrade(packages));
        let _ = self.hub.extensions.set(Arc::downgrade(packages));
    }
}

impl dupin_extension_bridge::storage::SyncHost for ExtensionSync {
    fn synced_name(&self, package: &dupin_extension_bridge::PackageId) -> Option<String> {
        let lock = crate::extensions::installed::shared()?.read().ok()?;
        let entry = lock.packages.get(package.as_str())?;
        entry.commit.as_ref()?;
        Some(dupin_extension_bridge::storage::synced_namespace(
            &entry.source,
            package,
        ))
    }

    fn open(
        &self,
        storage: &Storage,
        namespace: &str,
        synced: &str,
        limits: Limits,
    ) -> Option<Result<Store, Error>> {
        let vault = self.hub.vault()?;
        Some(storage.open_synced_as(namespace, synced, limits, &vault))
    }

    fn opened(&self, namespace: &str, synced: &str, store: &Arc<Store>) {
        let packages = self.packages.get().cloned();
        let namespace = namespace.to_owned();
        self.hub.register_extension(synced.to_owned(), store, move || {
            if let Some(packages) = packages.as_ref().and_then(Weak::upgrade) {
                packages.reopen(&namespace);
            }
        });
    }

    fn left(&self, synced: &str) {
        self.hub.leave_extension(synced);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_namespaces_sync() {
        assert_eq!(mode("usage"), Some(Mode::PerDevice));
        assert_eq!(mode("snippets"), Some(Mode::Lww));
        assert_eq!(mode("snapshots"), None, "the design keeps snapshots on each Mac");
        assert_eq!(mode("settings"), Some(Mode::Lww));
        assert_eq!(
            mode("settings-local"),
            None,
            "device-local settings never leave the Mac"
        );
    }

    #[test]
    fn a_synced_namespace_opens_under_the_vault_while_sync_is_on_and_others_never_do() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().join("storage"), dupin_storage::MemoryKey::random());
        let vault = VaultKey::new([5; 16], 1, dupin_storage::DataKey::generate().unwrap()).unwrap();
        let reopened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hub = Hub::default();
        let store = hub.open(&storage, "snippets", Limits::default()).unwrap();
        let local_id = store.namespace_id();
        let counter = reopened.clone();
        hub.register(
            "snippets",
            &store,
            move || {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            },
            || {},
        );
        hub.set_vault(Some(vault.clone()));
        assert_eq!(reopened.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(hub.open_stores().len(), 1);
        drop(store);
        let synced = hub.open(&storage, "snippets", Limits::default()).unwrap();
        assert_eq!(synced.namespace_id(), vault.namespace_id("snippets"));
        assert_ne!(synced.namespace_id(), local_id);
        let snapshots = hub.open(&storage, "snapshots", Limits::default()).unwrap();
        assert_ne!(snapshots.namespace_id(), vault.namespace_id("snapshots"));
        hub.set_vault(None);
        drop(synced);
        assert!(hub.open_stores().is_empty(), "a dropped store isn't synced");
    }
}
