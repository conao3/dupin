use std::io::Write;
use std::path::PathBuf;

pub fn warn(message: &str) {
    eprintln!("dupin: {message}");
    let Some(dir) = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Logs/Dupin")) else {
        return;
    };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("dupin.log"))?;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        writeln!(file, "{secs} {message}")
    };
    if let Err(e) = write() {
        eprintln!("dupin: couldn't write the log file: {e}");
    }
}
