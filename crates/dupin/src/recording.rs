use std::ffi::{CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const RECORDING: &str = "DUPIN_RECORDING";

pub fn active() -> bool {
    static ACTIVE: OnceLock<bool> = OnceLock::new();
    *ACTIVE.get_or_init(|| std::env::var_os(RECORDING).is_some_and(|value| value == "1") && scratch_home())
}

fn scratch_home() -> bool {
    std::env::var_os("HOME").is_some_and(|home| account_home().is_some_and(|account| account != home))
}

fn account_home() -> Option<PathBuf> {
    let mut buffer = vec![0u8; 4096];
    // SAFETY: A zeroed `passwd` is a valid out-parameter for `getpwuid_r`.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: `entry` and `buffer` outlive the call, and the buffer's length is passed with it.
    let status = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    // SAFETY: On success `pw_dir` points at a NUL-terminated string inside `buffer`.
    let dir = unsafe { CStr::from_ptr(entry.pw_dir) };
    Some(PathBuf::from(OsStr::from_bytes(dir.to_bytes())))
}
