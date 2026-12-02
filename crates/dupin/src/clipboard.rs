use std::sync::{Arc, RwLock};

use dupin_core::config;
use dupin_extension_bridge::{Bridge, Origin, PackageId};

pub(crate) const PACKAGE: &str = "clipboard-history";

pub struct Clipboard {
    settings: Arc<RwLock<config::Clipboard>>,
    enabled: bool,
}

impl Clipboard {
    pub fn new(config: &config::Clipboard) -> Self {
        Self {
            settings: Arc::new(RwLock::new(config.clone())),
            enabled: config.enabled,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn settings(&self) -> Arc<RwLock<config::Clipboard>> {
        self.settings.clone()
    }

    pub fn start(&self, bridge: &Bridge) {
        if !self.enabled {
            delete(bridge);
        }
    }

    pub fn apply(&mut self, config: &config::Clipboard, bridge: &Bridge) -> bool {
        *self
            .settings
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = config.clone();
        let toggled = self.enabled != config.enabled;
        self.enabled = config.enabled;
        if toggled && !config.enabled {
            forget(bridge);
        }
        toggled
    }
}

fn forget(bridge: &Bridge) {
    let bridge = bridge.clone();
    std::thread::spawn(move || delete(&bridge));
}

fn delete(bridge: &Bridge) {
    let packages = [
        (format!("bundled:{PACKAGE}"), Origin::Bundled),
        (PACKAGE.to_owned(), Origin::User),
    ];
    for (id, origin) in packages {
        let Ok(id) = PackageId::new(id) else { continue };
        if let Err(error) = bridge.delete_data(&id, origin) {
            crate::log::warn(&format!("couldn't delete the stored clipboard history: {error}"));
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureEntry {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    files: Vec<std::path::PathBuf>,
    #[serde(default)]
    image: Option<std::path::PathBuf>,
    #[serde(default)]
    source: Option<String>,
    age: u64,
}

fn fixture_records(now_ms: u64) -> Vec<dupin_storage::NewRecord> {
    let Some(path) = std::env::var_os("DUPIN_HEADLESS_CLIPBOARD") else {
        return Vec::new();
    };
    let folder = std::path::Path::new(&path)
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default();
    let entries: Vec<FixtureEntry> = match std::fs::read_to_string(&path)
        .map_err(|error| error.to_string())
        .and_then(|source| serde_json::from_str(&source).map_err(|error| error.to_string()))
    {
        Ok(entries) => entries,
        Err(error) => {
            crate::log::warn(&format!("couldn't read the clipboard fixture: {error}"));
            return Vec::new();
        }
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            let copied_at = now_ms.saturating_sub(entry.age * 1000);
            let mut blobs = Vec::new();
            let mut data = match (entry.text, entry.image) {
                (Some(text), _) => serde_json::json!({ "kind": "text", "text": text, "copiedAt": copied_at }),
                (None, Some(image)) => {
                    let png = std::fs::read(folder.join(&image))
                        .inspect_err(|error| {
                            crate::log::warn(&format!(
                                "couldn't read the clipboard fixture's {}: {error}",
                                image.display()
                            ));
                        })
                        .ok()?;
                    let (width, height) = png_size(&png)?;
                    let size = png.len();
                    blobs.push(png);
                    serde_json::json!({
                        "kind": "image", "width": width, "height": height, "size": size, "copiedAt": copied_at,
                    })
                }
                (None, None) => {
                    let files: Vec<_> = entry
                        .files
                        .iter()
                        .map(|path| {
                            serde_json::json!({
                                "path": path,
                                "name": path.file_name().map(|name| name.to_string_lossy()),
                                "folder": path.parent().map(|parent| dupin_core::item::tilde(&parent.to_string_lossy())),
                            })
                        })
                        .collect();
                    serde_json::json!({ "kind": "files", "files": files, "copiedAt": copied_at })
                }
            };
            if let Some(source) = entry.source {
                data["source"] = source.into();
            }
            Some(dupin_storage::NewRecord { data, blobs })
        })
        .collect()
}

fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let header = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?.get(8..16)?;
    let (width, height) = header.split_at(4);
    Some((
        u32::from_be_bytes(width.try_into().ok()?),
        u32::from_be_bytes(height.try_into().ok()?),
    ))
}

pub fn headless_storage() -> Option<dupin_extension_bridge::PackageStorage> {
    dupin_storage::scratch_process();
    let root = tempfile::Builder::new()
        .prefix("dupin-headless-storage-")
        .tempdir()
        .ok()?
        .keep();
    let storage = dupin_storage::Storage::new(root, dupin_storage::MemoryKey::random());
    seed_fixture(&storage);
    Some(dupin_extension_bridge::PackageStorage::new(storage))
}

pub fn seed_fixture(storage: &dupin_storage::Storage) {
    let records = fixture_records(crate::extensions::Clock::launcher().now_ms());
    if records.is_empty() {
        return;
    }
    let Ok(package) = dupin_extension_bridge::PackageId::new(format!("bundled:{PACKAGE}")) else {
        return;
    };
    let namespace =
        dupin_extension_bridge::storage::namespace(&package, dupin_extension_bridge::Origin::Bundled);
    let store = match storage.open(&namespace, dupin_storage::Limits::default()) {
        Ok(store) => store,
        Err(error) => {
            crate::log::warn(&format!("couldn't seed the clipboard fixture: {error}"));
            return;
        }
    };
    for record in records {
        if let Err(error) = store.put(record) {
            crate::log::warn(&format!("couldn't seed the clipboard fixture: {error}"));
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_history(root: &std::path::Path) -> (Bridge, std::path::PathBuf) {
        let package = PackageId::new(format!("bundled:{PACKAGE}")).unwrap();
        let namespace = dupin_extension_bridge::storage::namespace(&package, Origin::Bundled);
        let storage = dupin_storage::Storage::new(root, dupin_storage::MemoryKey::random());
        storage
            .open(&namespace, dupin_storage::Limits::default())
            .unwrap()
            .put(dupin_storage::NewRecord {
                data: serde_json::json!({ "kind": "text", "text": "secret", "copiedAt": 0 }),
                blobs: Vec::new(),
            })
            .unwrap();
        let bridge = Bridge::new(
            dupin_extension_bridge::Broker::new(Default::default(), Default::default()),
            None,
            dupin_extension_bridge::Services {
                storage: Box::new(dupin_extension_bridge::PackageStorage::new(storage)),
                ..dupin_extension_bridge::Services::none()
            },
        );
        (bridge, root.join(namespace))
    }

    #[test]
    fn a_history_that_starts_off_deletes_what_it_stored_before() {
        let root = tempfile::tempdir().unwrap();
        let (bridge, namespace) = stored_history(root.path());
        let mut config = config::Clipboard::default();
        config.enabled = true;
        Clipboard::new(&config).start(&bridge);
        assert!(namespace.exists(), "kept while on");

        config.enabled = false;
        Clipboard::new(&config).start(&bridge);
        assert!(!namespace.exists(), "deleted at start while off");
    }
}
