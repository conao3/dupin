//! The standard Open panel, for the file, folder or program an extension scope is bound to.

use std::path::{Path, PathBuf};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSArray, NSBundle, NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// An executable file.
    Program,
    /// A macOS application bundle, without opening it.
    Application,
}

/// Asks the user to pick one item, with `message` saying what for. Returns `None` when they
/// cancel, or off the main thread, where AppKit can't show the panel.
pub fn choose(kind: Kind, message: &str) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(kind != Kind::Folder);
    panel.setCanChooseDirectories(kind == Kind::Folder);
    panel.setAllowsMultipleSelection(false);
    if kind == Kind::Application {
        let app_type = UTType::typeWithFilenameExtension(&NSString::from_str("app"))?;
        panel.setAllowedContentTypes(&NSArray::from_retained_slice(&[app_type]));
        panel.setTreatsFilePackagesAsDirectories(false);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(
            "/Applications",
        ))));
    }
    panel.setMessage(Some(&NSString::from_str(message)));
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    let path = panel.URL()?.path()?.to_string();
    Some(PathBuf::from(path))
}

/// Read only the selected bundle's identifier, without launching it.
pub fn application_id(path: &Path) -> Option<String> {
    if !path.extension()?.to_str()?.eq_ignore_ascii_case("app") {
        return None;
    }
    let bundle = NSBundle::bundleWithPath(&NSString::from_str(path.to_str()?))?;
    bundle
        .bundleIdentifier()
        .map(|id| id.to_string())
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_selected_application_id_without_launching_it() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("Browser.app");
        let contents = app.join("Contents");
        std::fs::create_dir_all(&contents).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>org.example.browser</string>
</dict></plist>"#,
        )
        .unwrap();
        assert_eq!(application_id(&app).as_deref(), Some("org.example.browser"));
        assert_eq!(application_id(&contents.join("Info.plist")), None);
    }
}
