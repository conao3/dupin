use std::io::Write;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

pub fn warn(message: &str) {
    eprintln!("dupin: {message}");
    #[cfg(target_os = "macos")]
    let dir = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Logs/Dupin"));
    #[cfg(target_os = "linux")]
    let dir = crate::store::support_dir();
    let Some(dir) = dir else {
        return;
    };
    let write = || -> std::io::Result<()> {
        #[cfg(target_os = "macos")]
        std::fs::create_dir_all(&dir)?;
        #[cfg(target_os = "linux")]
        crate::platform::dirs::create_private(&dir)?;
        #[cfg(target_os = "macos")]
        let mut options = std::fs::OpenOptions::new();
        #[cfg(target_os = "linux")]
        let mut options = crate::platform::dirs::private_file();
        let mut file = options.create(true).append(true).open(dir.join("dupin.log"))?;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        writeln!(file, "{secs} {message}")
    };
    if let Err(e) = write() {
        eprintln!("dupin: couldn't write the log file: {e}");
    }
}
