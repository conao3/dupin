use std::io;
use std::path::{Path, PathBuf};

const UNSUPPORTED: &str = "File operations aren't supported on Linux yet.";

#[derive(Clone, Default)]
pub struct FileTransfers(());

impl FileTransfers {
    pub fn recover_abandoned_copies(&self) -> io::Result<()> {
        Ok(())
    }

    pub fn move_to(&self, _path: &Path, _folder: &Path) -> Result<PathBuf, String> {
        Err(UNSUPPORTED.into())
    }

    pub fn copy_to(&self, _path: &Path, _folder: &Path) -> Result<PathBuf, String> {
        Err(UNSUPPORTED.into())
    }

    pub fn duplicate(&self, _path: &Path) -> Result<PathBuf, String> {
        Err(UNSUPPORTED.into())
    }
}

pub fn rename(_path: &Path, _name: &str) -> Result<PathBuf, String> {
    Err(UNSUPPORTED.into())
}

pub fn compress(_path: &Path) -> Result<PathBuf, String> {
    Err(UNSUPPORTED.into())
}

pub fn has_extension(path: &Path) -> bool {
    !path.is_dir()
}
