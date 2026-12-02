use std::path::PathBuf;

pub fn path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .unwrap_or_default()
}

pub fn info_string(key: &str) -> Option<String> {
    (key == "CFBundleShortVersionString").then(|| include_str!("../../../VERSION").trim().into())
}
