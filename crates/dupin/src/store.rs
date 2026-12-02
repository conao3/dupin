use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub fn support_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support/Dupin"))
}

#[cfg(target_os = "macos")]
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(|base| PathBuf::from(base).join("dupin"))
        .or_else(support_dir)
}

#[cfg(target_os = "linux")]
pub fn support_dir() -> Option<PathBuf> {
    crate::platform::dirs::state()
}

#[cfg(target_os = "linux")]
pub fn data_dir() -> Option<PathBuf> {
    crate::platform::dirs::data()
}

pub const LEGACY_HISTORY: &str = "history.json";

pub fn legacy_history_path() -> Option<PathBuf> {
    support_dir().map(|dir| dir.join(LEGACY_HISTORY))
}

pub fn headless_history() -> dupin_core::History {
    legacy_history_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| dupin_core::History::from_json(&text).ok())
        .unwrap_or_default()
}

pub fn usage_dir() -> Option<PathBuf> {
    crate::extensions::access::storage_path().map(|dir| dir.join("usage"))
}
