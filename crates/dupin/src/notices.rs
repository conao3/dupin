use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const FILE: &str = "ThirdPartyNotices.txt";

pub fn path() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let executable = std::env::current_exe().ok()?.canonicalize().ok()?;
        in_app(&executable).filter(|path| path.is_file())
    })
    .as_deref()
}

#[cfg(target_os = "macos")]
fn in_app(executable: &Path) -> Option<PathBuf> {
    crate::extensions::bundled::resources(executable).map(|resources| resources.join(FILE))
}

#[cfg(target_os = "linux")]
fn in_app(executable: &Path) -> Option<PathBuf> {
    let bin = executable.parent()?;
    (bin.file_name()? == "bin").then_some(bin.parent()?.join("share/doc/dupin").join(FILE))
}

pub fn read() -> Result<(PathBuf, String), String> {
    let path =
        path().ok_or("third-party notices are included in the package built by `nix build .#dupin`")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
    Ok((path.to_owned(), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_keeps_its_notices_in_its_resources() {
        #[cfg(target_os = "macos")]
        assert_eq!(
            in_app(Path::new("/Applications/Dupin.app/Contents/MacOS/dupin")),
            Some(PathBuf::from(
                "/Applications/Dupin.app/Contents/Resources/ThirdPartyNotices.txt"
            ))
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            in_app(Path::new("/prefix/bin/dupin")),
            Some(PathBuf::from("/prefix/share/doc/dupin/ThirdPartyNotices.txt"))
        );
        assert_eq!(in_app(Path::new("/repo/target/debug/dupin")), None);
    }
}
