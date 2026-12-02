use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Program,
    Application,
}

pub fn choose(_kind: Kind, _message: &str) -> Option<PathBuf> {
    None
}

pub fn application_id(path: &Path) -> Option<String> {
    path.file_name()?.to_str().map(str::to_owned)
}
