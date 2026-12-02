use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dupin_js_runtime::Diagnostic;

use crate::build::{BuildOptions, Rolldown, bundle, missing_rolldown};
use crate::manifest::{MANIFEST_FILE, read_package};

const REVISIONS: &str = ".dev";
const KEPT_REVISIONS: usize = 2;
const MAX_WATCHED_FILES: usize = 10_000;
const MAX_WATCHED_DEPTH: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub name: String,
    pub revision: u64,
    pub link: PathBuf,
}

pub struct DevCopy<'a> {
    pub package_dir: &'a Path,
    pub extensions: &'a Path,
    pub rolldown: Option<&'a Rolldown>,
    pub options: BuildOptions,
    pub validate: &'a dyn Fn(&Path) -> Result<(), Diagnostic>,
}

impl DevCopy<'_> {
    pub(crate) fn publish(&self) -> Result<Published, Diagnostic> {
        publish(
            self.package_dir,
            self.extensions,
            self.rolldown,
            self.options,
            self.validate,
        )
    }

    pub fn watch(
        &self,
        interval: Duration,
        keep_going: &dyn Fn() -> bool,
        report: &mut dyn FnMut(Result<Published, Diagnostic>),
    ) {
        let mut seen = Fingerprint::of(self.package_dir);
        report(self.publish());
        while keep_going() {
            std::thread::sleep(interval);
            let now = Fingerprint::of(self.package_dir);
            if now == seen {
                continue;
            }
            seen = now;
            loop {
                std::thread::sleep(interval);
                let settled = Fingerprint::of(self.package_dir);
                if settled == seen {
                    break;
                }
                seen = settled;
            }
            report(self.publish());
        }
    }
}

fn publish(
    package_dir: &Path,
    extensions: &Path,
    rolldown: Option<&Rolldown>,
    options: BuildOptions,
    validate: &dyn Fn(&Path) -> Result<(), Diagnostic>,
) -> Result<Published, Diagnostic> {
    let package = read_package(package_dir)?;
    let link = extensions.join(&package.name);
    let revisions = extensions.join(REVISIONS).join(&package.name);
    ensure_development_link(&link, &package.name)?;
    std::fs::create_dir_all(&revisions).map_err(|error| unwritable(&revisions, &error))?;
    remove_partials(&revisions);

    let revision = existing_revisions(&revisions).last().copied().unwrap_or(0) + 1;
    let staging = revisions.join(format!("r{revision}.partial"));
    let filled = fill(package_dir, &staging, &package, rolldown, options).and_then(|()| validate(&staging));
    if let Err(error) = filled {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    let target = revisions.join(format!("r{revision}"));
    std::fs::rename(&staging, &target).map_err(|error| unwritable(&target, &error))?;

    let relative = Path::new(REVISIONS)
        .join(&package.name)
        .join(format!("r{revision}"));
    let pending = extensions.join(format!(".{}.dev-link", package.name));
    let _ = std::fs::remove_file(&pending);
    std::os::unix::fs::symlink(&relative, &pending).map_err(|error| unwritable(&pending, &error))?;
    std::fs::rename(&pending, &link).map_err(|error| {
        let _ = std::fs::remove_file(&pending);
        unwritable(&link, &error)
    })?;

    let existing = existing_revisions(&revisions);
    for old in &existing[..existing.len().saturating_sub(KEPT_REVISIONS)] {
        let _ = std::fs::remove_dir_all(revisions.join(format!("r{old}")));
    }
    Ok(Published {
        name: package.name,
        revision,
        link,
    })
}

fn ensure_development_link(link: &Path, name: &str) -> Result<(), Diagnostic> {
    match std::fs::read_link(link) {
        Ok(target) if target.starts_with(Path::new(REVISIONS).join(name)) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(Diagnostic::new(
            "dev-target-occupied",
            "is already an installed extension, not a development copy",
        )
        .file(link.display().to_string())
        .hint(format!(
            "Move or remove the installed `{name}`, or rename the package in package.json."
        ))),
    }
}

fn fill(
    package_dir: &Path,
    staging: &Path,
    package: &crate::PackageInfo,
    rolldown: Option<&Rolldown>,
    options: BuildOptions,
) -> Result<(), Diagnostic> {
    std::fs::create_dir_all(staging).map_err(|error| unwritable(staging, &error))?;
    copy(&package_dir.join(MANIFEST_FILE), &staging.join(MANIFEST_FILE))?;
    if let Some(icon) = &package.icon {
        let image = dupin_js_runtime::package_file(package_dir, icon)
            .map_err(|diagnostic| diagnostic.file(MANIFEST_FILE).field("dupin.icon"))?;
        copy(&image, &staging.join(icon))?;
    }
    for shader in &package.shaders {
        let file = dupin_js_runtime::package_file(package_dir, shader)
            .map_err(|diagnostic| diagnostic.file(MANIFEST_FILE).field("dupin.shaders"))?;
        copy(&file, &staging.join(shader))?;
    }
    if package.shader_pack {
        return Ok(());
    }
    if package.needs_build() {
        let rolldown = rolldown.ok_or_else(missing_rolldown)?;
        return bundle(
            package_dir,
            package,
            rolldown,
            &staging.join(&package.main),
            options,
        );
    }
    for (name, path) in dupin_js_runtime::source_files(package_dir, &package.main)? {
        copy(&path, &staging.join(name))?;
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), Diagnostic> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|error| unwritable(parent, &error))?;
    }
    std::fs::copy(from, to)
        .map(drop)
        .map_err(|error| unwritable(to, &error))
}

fn existing_revisions(revisions: &Path) -> Vec<u64> {
    let mut found: Vec<u64> = std::fs::read_dir(revisions)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str()?.strip_prefix('r')?.parse().ok())
        .collect();
    found.sort_unstable();
    found
}

fn remove_partials(revisions: &Path) {
    for entry in std::fs::read_dir(revisions).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().ends_with(".partial") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn unwritable(path: &Path, error: &std::io::Error) -> Diagnostic {
    Diagnostic::new("unwritable", format!("Couldn't write it: {error}")).file(path.display().to_string())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Fingerprint(Vec<(PathBuf, u64, Option<SystemTime>)>);

impl Fingerprint {
    pub(crate) fn of(package_dir: &Path) -> Self {
        let skipped: Vec<PathBuf> = read_package(package_dir)
            .ok()
            .filter(|package| package.needs_build())
            .map(|package| {
                let map = format!("{}.map", package.main);
                vec![PathBuf::from(package.main), PathBuf::from(map)]
            })
            .unwrap_or_default();
        let mut entries = Vec::new();
        let mut pending = vec![(PathBuf::new(), 0)];
        while let Some((relative, depth)) = pending.pop() {
            let Ok(read) = std::fs::read_dir(package_dir.join(&relative)) else {
                continue;
            };
            for entry in read.flatten() {
                let name = entry.file_name();
                let text = name.to_string_lossy();
                if text.starts_with('.') || text == "node_modules" {
                    continue;
                }
                let path = relative.join(&name);
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                if metadata.is_dir() {
                    if depth + 1 < MAX_WATCHED_DEPTH {
                        pending.push((path, depth + 1));
                    }
                } else if !skipped.contains(&path) && entries.len() < MAX_WATCHED_FILES {
                    entries.push((path, metadata.len(), metadata.modified().ok()));
                }
            }
        }
        entries.sort();
        Self(entries)
    }
}
