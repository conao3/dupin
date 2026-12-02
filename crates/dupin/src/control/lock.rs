use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

pub(super) const LOCK_FILE: &str = "control.lock";

pub(super) struct DirectoryLock {
    file: Option<File>,
    _claim: Claim,
}

impl DirectoryLock {
    pub(super) fn take(directory: &Path) -> io::Result<Self> {
        let mut claimed = claimed();
        if claimed.contains(directory) {
            return Err(owned_already());
        }
        let file = Self::open(directory)?;
        claimed.insert(directory.to_owned());
        Ok(Self {
            file: Some(file),
            _claim: Claim(directory.to_owned()),
        })
    }

    fn open(directory: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(directory.join(LOCK_FILE))?;
        let meta = file.metadata()?;
        // SAFETY: geteuid has no preconditions.
        if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(io::Error::other("unsafe control path ownership or permissions"));
        }
        if let Err(error) = lock_for_this_process(&file) {
            return Err(match error.raw_os_error() {
                Some(libc::EAGAIN | libc::EACCES) => owned_already(),
                _ => error,
            });
        }
        Ok(file)
    }
}

impl Drop for DirectoryLock {
    fn drop(&mut self) {
        drop(self.file.take());
    }
}

fn lock_for_this_process(file: &File) -> io::Result<()> {
    let whole = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_WRLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
    };
    // SAFETY: file owns a valid descriptor, and `whole` is the struct F_SETLK reads.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &raw const whole) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct Claim(PathBuf);

impl Drop for Claim {
    fn drop(&mut self) {
        claimed().remove(&self.0);
    }
}

fn claimed() -> std::sync::MutexGuard<'static, HashSet<PathBuf>> {
    static CLAIMED: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    CLAIMED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn owned_already() -> io::Error {
    io::Error::new(
        io::ErrorKind::AddrInUse,
        "control server already owns the directory",
    )
}
