use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dupin_spawn::Command;

use super::Feed;

const ARCHIVED_BUNDLE: &str = "Dupin.app";
const PREFIX: &str = ".Dupin-update-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Method {
    Install,
    DownloadOnly,
}

impl Method {
    fn of(bundle: &Path, writable: impl Fn(&Path) -> bool) -> Method {
        let translocated = bundle.components().any(|c| c.as_os_str() == "AppTranslocation");
        if !translocated && writable(bundle) && bundle.parent().is_some_and(&writable) {
            Method::Install
        } else {
            Method::DownloadOnly
        }
    }
}

fn writable(path: &Path) -> bool {
    CString::new(path.as_os_str().as_bytes())
        // SAFETY: The string is NUL-terminated and outlives the call; access has no side effects.
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

pub(super) struct Installed {
    pub bundle: PathBuf,
    pub feed: String,
    pub build: u64,
    requirement: String,
    pub method: Method,
}

#[derive(Debug)]
pub(super) struct Staged {
    pub update: PathBuf,
    pub installed: PathBuf,
    pub version: String,
}

impl Installed {
    pub fn current() -> Result<Option<Installed>, String> {
        let Some(feed) = crate::platform::bundle::info_string("DupinUpdateFeed") else {
            return Ok(None);
        };
        let bundle = crate::platform::bundle::path();
        let build = crate::platform::bundle::info_string("CFBundleVersion")
            .and_then(|v| v.parse().ok())
            .ok_or("CFBundleVersion is not a build number")?;
        let requirement = developer_id_requirement(&bundle)?;
        Ok(Some(Installed {
            method: Method::of(&bundle, writable),
            bundle,
            feed,
            build,
            requirement,
        }))
    }

    pub fn fetch_feed(&self) -> Result<Feed, String> {
        Feed::parse(&output(curl(Duration::from_secs(60)).arg(&self.feed))?)
    }

    pub fn stage(&self, feed: &Feed) -> Result<Staged, String> {
        let parent = self
            .bundle
            .parent()
            .ok_or("the app bundle has no parent folder")?;
        let folder = staging_folder(parent)?;
        match self
            .download(feed, &folder)
            .and_then(|new| self.verify(&new).map(|()| new))
        {
            Ok(update) => Ok(Staged {
                update,
                installed: self.bundle.clone(),
                version: feed.version.clone(),
            }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&folder);
                Err(e)
            }
        }
    }

    fn download(&self, feed: &Feed, folder: &Path) -> Result<PathBuf, String> {
        let zip = folder.join("update.zip");
        output(
            curl(Duration::from_mins(15))
                .arg("--output")
                .arg(&zip)
                .arg(&feed.url),
        )?;
        let sum = output(Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(&zip))?;
        if sum.split_whitespace().next() != Some(feed.sha256.as_str()) {
            return Err("the download doesn't match the feed's checksum".into());
        }
        output(
            Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(&zip)
                .arg(folder),
        )?;
        let _ = std::fs::remove_file(&zip);
        Ok(folder.join(ARCHIVED_BUNDLE))
    }

    fn verify(&self, new: &Path) -> Result<(), String> {
        output(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(format!("-R={}", self.requirement))
                .arg(new),
        )
        .map_err(|e| format!("the update isn't signed as this app is: {e}"))?;
        output(
            Command::new("/usr/sbin/spctl")
                .args(["--assess", "--type", "execute"])
                .arg(new),
        )
        .map_err(|e| format!("Gatekeeper rejects the update: {e}"))?;
        let signed_build = info_value(new, "CFBundleVersion")?
            .parse::<u64>()
            .map_err(|_| "the update's CFBundleVersion is not a build number")?;
        if signed_build <= self.build {
            return Err(format!(
                "the update is build {signed_build}, not newer than {}",
                self.build
            ));
        }
        if info_value(new, "DupinUpdateFeed")? != self.feed {
            return Err("the update belongs to another channel".into());
        }
        Ok(())
    }
}

impl Staged {
    pub fn swap(&self) -> std::io::Result<()> {
        swap(&self.update, &self.installed)
    }

    pub fn discard(self) {
        if let Some(folder) = self.update.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

fn staging_folder(parent: &Path) -> Result<PathBuf, String> {
    tempfile::Builder::new()
        .prefix(PREFIX)
        .tempdir_in(parent)
        .map(tempfile::TempDir::keep)
        .map_err(|e| format!("couldn't create a staging folder in {}: {e}", parent.display()))
}

fn swap(update: &Path, installed: &Path) -> std::io::Result<()> {
    let from = CString::new(update.as_os_str().as_bytes())?;
    let to = CString::new(installed.as_os_str().as_bytes())?;
    // SAFETY: Both strings are NUL-terminated and outlive the call.
    #[cfg(target_os = "macos")]
    let swapped = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    #[cfg(target_os = "linux")]
    // SAFETY: Both strings are NUL-terminated and outlive the call.
    let swapped = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if swapped != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn remove_beside(bundle: &Path) {
    let Some(entries) = bundle.parent().and_then(|p| std::fs::read_dir(p).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(PREFIX));
        if ours
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && path != bundle
            && let Err(e) = std::fs::remove_dir_all(&path)
        {
            crate::log::warn(&format!("couldn't remove {}: {e}", path.display()));
        }
    }
}

fn curl(max: Duration) -> Command {
    crate::http::curl(max, &["--location"])
}

fn info_value(bundle: &Path, key: &str) -> Result<String, String> {
    let value = output(
        Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-"])
            .arg(bundle.join("Contents/Info.plist")),
    )?;
    Ok(value.trim().to_owned())
}

pub(crate) fn developer_id_requirement(bundle: &Path) -> Result<String, String> {
    let requirement = designated_requirement(bundle)?;
    if !requirement.contains("anchor apple generic") {
        return Err(format!("{} is not signed with a Developer ID", bundle.display()));
    }
    Ok(requirement)
}

fn designated_requirement(bundle: &Path) -> Result<String, String> {
    let out = output(
        Command::new("/usr/bin/codesign")
            .args(["--display", "--requirements", "-"])
            .arg(bundle),
    )?;
    out.lines()
        .find_map(|line| line.trim_start_matches("# ").strip_prefix("designated => "))
        .map(str::to_owned)
        .ok_or_else(|| format!("{} has no designated requirement", bundle.display()))
}

fn output(command: &mut Command) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let out = command
        .output()
        .map_err(|e| format!("couldn't run {program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy_owned(out.stdout))
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn installs_only_where_the_bundle_can_be_replaced() {
        let everywhere = |_: &Path| true;
        let app = Path::new("/Applications/Dupin.app");
        assert_eq!(Method::of(app, everywhere), Method::Install);
        assert_eq!(
            Method::of(app, |p: &Path| p != Path::new("/Applications")),
            Method::DownloadOnly
        );
        assert_eq!(Method::of(app, |p: &Path| p != app), Method::DownloadOnly);
        let translocated = Path::new("/private/var/folders/x/AppTranslocation/1234/d/Dupin.app");
        assert_eq!(Method::of(translocated, everywhere), Method::DownloadOnly);
    }

    #[test]
    fn a_temporary_folder_is_writable_and_the_system_is_not() {
        let root = temporary("writable");
        assert!(writable(&root));
        assert!(!writable(Path::new("/System/Applications")));
        let _ = std::fs::remove_dir_all(root);
    }

    pub(in crate::update) fn temporary(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("dupin-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    pub(in crate::update) fn bundle(path: &Path, marker: &str) {
        std::fs::create_dir_all(path.join("Contents")).unwrap();
        std::fs::write(path.join("Contents/marker"), marker).unwrap();
    }

    pub(in crate::update) fn marker(path: &Path) -> String {
        std::fs::read_to_string(path.join("Contents/marker")).unwrap()
    }

    #[test]
    fn the_swap_exchanges_the_bundles_and_launch_removes_the_old_one() {
        let root = temporary("swap");
        let installed = root.join("Dupin Nightly.app");
        bundle(&installed, "old");
        let folder = root.join(format!("{PREFIX}42"));
        let update = folder.join(ARCHIVED_BUNDLE);
        bundle(&update, "new");

        swap(&update, &installed).unwrap();
        assert_eq!(marker(&installed), "new");
        assert_eq!(marker(&update), "old");

        remove_beside(&installed);
        assert!(!folder.exists());
        assert_eq!(marker(&installed), "new");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn staging_ignores_folders_planted_under_predictable_names() {
        let root = temporary("planted");
        for build in 0..64 {
            std::fs::create_dir(root.join(format!("{PREFIX}{build}"))).unwrap();
        }

        let first = staging_folder(&root).unwrap();
        let second = staging_folder(&root).unwrap();
        assert_ne!(first, second);
        for folder in [&first, &second] {
            assert_eq!(folder.parent(), Some(root.as_path()));
            let name = folder.file_name().unwrap().to_str().unwrap();
            assert!(name.starts_with(PREFIX), "{name}");
            assert!(std::fs::read_dir(folder).unwrap().next().is_none());
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn launch_cleanup_leaves_what_isnt_a_staging_folder() {
        let root = temporary("cleanup");
        let installed = root.join("Dupin.app");
        bundle(&installed, "running");
        bundle(&root.join("Other.app"), "other");
        std::fs::write(root.join(format!("{PREFIX}notes")), "a file").unwrap();
        let precious = root.join("precious");
        bundle(&precious, "precious");
        std::os::unix::fs::symlink(&precious, root.join(format!("{PREFIX}link"))).unwrap();
        let unused = root.join(format!("{PREFIX}7"));
        bundle(&unused.join(ARCHIVED_BUNDLE), "unused");

        remove_beside(&installed);
        assert!(!unused.exists());
        assert_eq!(marker(&installed), "running");
        assert!(root.join("Other.app").exists());
        assert!(root.join(format!("{PREFIX}notes")).exists());
        assert!(root.join(format!("{PREFIX}link")).exists());
        assert_eq!(marker(&precious), "precious");
        let _ = std::fs::remove_dir_all(root);
    }
}
