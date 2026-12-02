use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub fn paths() -> HashSet<PathBuf> {
    HashSet::new()
}

pub fn is_running(running: &HashSet<PathBuf>, path: &Path) -> bool {
    running.contains(path)
}
