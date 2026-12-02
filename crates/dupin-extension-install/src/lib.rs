mod discover;
mod error;
mod git;
mod github;
mod hash;
mod integrity;
mod lock;
mod manifest;
mod place;
pub mod shaders;
mod source;
mod tarball;
mod tree;
mod version;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub use discover::{Found, Manifest, Repository, TOPIC};
pub use error::Error;
pub use git::Git;
pub use github::GitHub;
pub use hash::content_hash;
pub use integrity::Integrity;
pub use lock::{Entry, Lock, LockStore, MAX_PACKAGES, MemoryLock, guard_path};
use manifest::Package;
use source::Source;

use lock::Guard;
use tree::{Listing, Stage};

pub type Taken<'a> = &'a dyn Fn(&str) -> Option<String>;

pub type Outcomes = Vec<(String, Result<Change, Error>)>;

pub struct Installer {
    pub extensions: PathBuf,
    pub lock: Box<dyn LockStore>,
    pub guard: PathBuf,
    pub git: Git,
    pub github: GitHub,
    pub bundled: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    pub title: String,
    pub entry: Entry,
    pub previous: Option<Entry>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl Change {
    pub fn unchanged(&self) -> bool {
        self.previous.as_ref().is_some_and(|previous| {
            previous.content_hash == self.entry.content_hash && previous.commit == self.entry.commit
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Installed,
    Missing,
    Modified(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub entry: Entry,
    pub state: State,
}

struct Target<'a> {
    source: Source,
    name: Option<&'a str>,
    locked: Option<&'a Entry>,
}

impl Installer {
    pub fn install(&self, spec: &str, cwd: &Path, taken: Taken<'_>) -> Result<Change, Error> {
        let _guard = Guard::acquire(&self.guard)?;
        let source = Source::parse(spec, cwd)?;
        self.place(
            Target {
                source,
                name: None,
                locked: None,
            },
            taken,
        )
    }

    pub fn update(&self, name: Option<&str>, taken: Taken<'_>) -> Result<Outcomes, Error> {
        let _guard = Guard::acquire(&self.guard)?;
        let lock = self.lock.read()?;
        let names: Vec<String> = match name {
            Some(name) if lock.packages.contains_key(name) => vec![name.to_owned()],
            Some(name) => return Err(not_installed(name)),
            None => lock.packages.keys().cloned().collect(),
        };
        Ok(names
            .into_iter()
            .map(|name| {
                let entry = &lock.packages[&name];
                let result = Source::parse(&entry.source, Path::new("/")).and_then(|source| {
                    self.place(
                        Target {
                            source: source.with_rev(None),
                            name: Some(&name),
                            locked: None,
                        },
                        taken,
                    )
                });
                (name, result)
            })
            .collect())
    }

    pub fn sync(&self, taken: Taken<'_>) -> Result<Outcomes, Error> {
        let listed = self.list()?;
        let _guard = Guard::acquire(&self.guard)?;
        Ok(listed
            .into_iter()
            .filter(|listed| listed.state != State::Installed)
            .map(|Listed { name, entry, .. }| {
                let result = Source::parse(&entry.source, Path::new("/")).and_then(|source| {
                    let source = match &entry.commit {
                        Some(commit) => source.with_rev(Some(commit.clone())),
                        None => source,
                    };
                    self.place(
                        Target {
                            source,
                            name: Some(&name),
                            locked: Some(&entry),
                        },
                        taken,
                    )
                });
                (name, result)
            })
            .collect())
    }

    pub fn remove(&self, name: &str) -> Result<Entry, Error> {
        let _guard = Guard::acquire(&self.guard)?;
        let mut lock = self.lock.read()?;
        let entry = lock.packages.remove(name).ok_or_else(|| {
            let error = not_installed(name);
            if self.extensions.join(name).symlink_metadata().is_ok() {
                error.hint(format!(
                    "{} wasn't installed with `dupin ext install`; remove it where it came from, such as your Home Manager configuration.",
                    self.extensions.join(name).display()
                ))
            } else {
                error
            }
        })?;
        self.unlist(name, &lock)?;
        Ok(entry)
    }

    fn unlist(&self, name: &str, unlisted: &Lock) -> Result<(), Error> {
        let target = self.extensions.join(name);
        let stage = Stage::new(&self.extensions, "remove")?;
        let moved = target.symlink_metadata().is_ok();
        if moved {
            std::fs::rename(&target, stage.package())
                .map_err(|error| Error::io("io-error", format!("move {} aside", target.display()), error))?;
        }
        if let Err(error) = self.lock.write(unlisted) {
            if moved {
                let _ = std::fs::rename(stage.package(), &target);
            }
            return Err(error);
        }
        Ok(())
    }

    fn pin_and_place(
        &self,
        pinned: &Lock,
        before: &Lock,
        staged: &Path,
        destination: &Path,
    ) -> Result<(), Error> {
        self.lock.write(pinned)?;
        if let Err(error) = place::swap_into(staged, destination) {
            let _ = self.lock.write(before);
            return Err(Error::io(
                "io-error",
                format!("move the package to {}", destination.display()),
                error,
            ));
        }
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Listed>, Error> {
        let lock = self.lock.read()?;
        Ok(lock
            .packages
            .into_iter()
            .map(|(name, entry)| {
                let folder = self.extensions.join(&name);
                let state = if folder.symlink_metadata().is_err() {
                    State::Missing
                } else {
                    match content_hash(&folder) {
                        Ok(hash) if hash == entry.content_hash => State::Installed,
                        Ok(_) => State::Modified("its files differ from what was installed".into()),
                        Err(error) => State::Modified(error.to_string()),
                    }
                };
                Listed { name, entry, state }
            })
            .collect())
    }

    fn place(&self, target: Target<'_>, taken: Taken<'_>) -> Result<Change, Error> {
        let stage = Stage::new(&self.extensions, "install")?;
        let on = target.locked.and_then(|locked| locked.rev.as_deref());
        let fetched = match &target.source {
            Source::Path(folder) => {
                copy_folder(folder, &stage)?;
                None
            }
            Source::GitHub { owner, repo, rev } => {
                let scratch = Stage::outside_extensions()?;
                let repo = github::Repo {
                    owner,
                    name: repo,
                    scratch: &scratch.root,
                };
                let fetched = self.github.resolve(&repo, rev.as_deref(), on)?;
                self.github.export(&repo, &fetched.commit, &stage)?;
                Some(fetched)
            }
            Source::Git { url, rev } => {
                let scratch = Stage::outside_extensions()?;
                let repo = scratch.root.join("repo.git");
                let fetched = self.git.resolve(&repo, url, rev.as_deref(), on)?;
                self.git.export(&repo, &fetched.commit, &stage)?;
                Some(fetched)
            }
        };
        let staged = stage.package();
        std::fs::create_dir_all(&staged)
            .map_err(|error| Error::io("io-error", format!("create {}", staged.display()), error))?;
        let package = validate(&staged)?;
        if let Some(name) = target.name
            && name != package.name
        {
            return Err(Error::new(
                "renamed-package",
                format!("is now named `{}`, not `{name}`", package.name),
            )
            .file(manifest::PACKAGE_JSON)
            .field("name")
            .hint(format!(
                "Run `dupin ext remove {name}`, then install the package again."
            )));
        }
        let hash = content_hash(&staged).map_err(|error| Error::io("io-error", "hash the package", error))?;
        if let Some(expected) = target.locked.map(|locked| &locked.content_hash)
            && *expected != hash
        {
            return Err(Error::new(
                "hash-mismatch",
                format!("fetched {hash}, but the installed extensions list pins {expected}"),
            )
            .hint("The source no longer has the locked contents; run `dupin ext update` to move to what it has now."));
        }

        let mut lock = self.lock.read()?;
        let destination = self.extensions.join(&package.name);
        let previous = lock.packages.get(&package.name).cloned();
        if target.name.is_none()
            && let Some(previous) = &previous
            && previous.source != target.source.locator()
        {
            return Err(Error::new(
                "source-changed",
                format!(
                    "`{}` is already installed from {}, not {}",
                    package.name,
                    previous.source,
                    target.source.locator()
                ),
            )
            .file(manifest::PACKAGE_JSON)
            .field("name")
            .hint(format!(
                "Its grants belong to that source. To replace it, run `dupin ext remove {}`, then install again.",
                package.name
            )));
        }
        if previous.is_none() && destination.symlink_metadata().is_ok() {
            return Err(Error::new(
                "folder-exists",
                format!(
                    "{} already exists and wasn't installed with `dupin ext install`",
                    destination.display()
                ),
            )
            .hint("Move or delete that folder first, or give the package another name."));
        }
        if self.bundled.contains(&package.name) {
            return Err(Error::new(
                "name-bundled",
                format!(
                    "`{}` is the name of an extension bundled with Dupin",
                    package.name
                ),
            )
            .file(manifest::PACKAGE_JSON)
            .field("name")
            .hint(format!(
                "Give the package another name, or run `dupin ext eject {}` to edit the bundled one.",
                package.name
            )));
        }
        self.check_keyword(&package, taken)?;

        let (mut entry, added, removed) =
            next_entry(&target.source, fetched, &package, hash, previous.as_ref());
        if let Some(locked) = target.locked {
            entry.rev.clone_from(&locked.rev);
        }
        let change = Change {
            name: package.name.clone(),
            title: package.title.clone(),
            entry,
            previous: previous.clone(),
            added,
            removed,
        };
        if let Some(previous) = &previous
            && change.unchanged()
            && previous.source == change.entry.source
            && content_hash(&destination).is_ok_and(|installed| installed == previous.content_hash)
        {
            return Ok(Change {
                entry: previous.clone(),
                ..change
            });
        }

        let before = lock.clone();
        lock.packages.insert(package.name.clone(), change.entry.clone());
        self.pin_and_place(&lock, &before, &staged, &destination)?;
        Ok(change)
    }

    fn check_keyword(&self, package: &Package, taken: Taken<'_>) -> Result<(), Error> {
        let Some(keyword) = &package.keyword else {
            return Ok(());
        };
        let clash = |owner: String| {
            Error::new("keyword-taken", format!("`{keyword}` is already used by {owner}"))
            .file(manifest::PACKAGE_JSON)
            .field("dupin.keyword")
            .hint("Choose another `dupin.keyword`, or free this one in config.toml or by removing the extension that uses it.")
        };
        if let Some(owner) = taken(keyword) {
            return Err(clash(owner));
        }
        let Ok(entries) = std::fs::read_dir(&self.extensions) else {
            return Ok(());
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == package.name || !entry.path().is_dir() {
                continue;
            }
            if manifest::keyword_of(&entry.path()).as_ref() == Some(keyword) {
                return Err(clash(format!("the extension in `{name}`")));
            }
        }
        Ok(())
    }
}

fn not_installed(name: &str) -> Error {
    Error::new(
        "not-installed",
        format!("`{name}` wasn't installed with `dupin ext install`"),
    )
    .hint("`dupin ext list` shows what `dupin ext install` installed.")
}

fn next_entry(
    source: &Source,
    fetched: Option<git::Fetched>,
    package: &Package,
    content_hash: String,
    previous: Option<&Entry>,
) -> (Entry, Vec<String>, Vec<String>) {
    let requested: BTreeSet<_> = package.capabilities.iter().cloned().collect();
    let (added, removed) = match previous {
        None => (Vec::new(), Vec::new()),
        Some(previous) => {
            let before: BTreeSet<_> = previous.requested.iter().cloned().collect();
            (
                requested.difference(&before).cloned().collect(),
                before.difference(&requested).cloned().collect(),
            )
        }
    };
    let (commit, rev) = match fetched {
        Some(fetched) => (Some(fetched.commit), fetched.rev),
        None => (None, None),
    };
    let entry = Entry {
        source: source.locator(),
        rev,
        commit,
        content_hash,
        installed_at: lock::now(),
        version: package.version.clone(),
        keyword: package.keyword.clone(),
        requested: requested.into_iter().collect(),
    };
    (entry, added, removed)
}

fn validate(folder: &Path) -> Result<Package, Error> {
    let package = manifest::read(folder)?;
    if let Some(main) = &package.main {
        validate_entry(folder, main)?;
    }
    for shader in &package.shaders {
        validate_shader(folder, shader)?;
    }
    Ok(package)
}

fn validate_entry(folder: &Path, main_path: &str) -> Result<(), Error> {
    let main = Path::new(main_path);
    let extension = main
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    let declaration = [".d.ts", ".d.mts", ".d.tsx"]
        .iter()
        .any(|suffix| main_path.ends_with(suffix));
    let module = matches!(extension, "js" | "mjs" | "ts" | "mts" | "tsx") && !declaration;
    if tree::check_path(main_path).is_err() || !module {
        let error = Error::new(
            "invalid-manifest",
            "must be a relative path to a .js, .mjs, .ts, .mts or .tsx module inside the package",
        )
        .file(manifest::PACKAGE_JSON)
        .field("dupin.main");
        return Err(match extension {
            "jsx" => error.hint("Dupin runs JavaScript and erasable TypeScript only: build the entry with `dupin ext build`, commit the output and point `dupin.main` at it."),
            _ if declaration => error.hint("A declaration file only describes types: point `dupin.main` at the module itself."),
            _ => error,
        });
    }
    let entry = folder.join(main);
    let is_file = entry.symlink_metadata().is_ok_and(|metadata| metadata.is_file());
    if !is_file {
        return Err(Error::new("missing-entry", "is not in the package")
            .file(main_path)
            .hint("Commit the entry, built if the package has a build: Dupin never runs a build or a package manager when it installs."));
    }
    let source =
        std::fs::read(&entry).map_err(|error| Error::io("io-error", format!("read {main_path}"), error))?;
    if std::str::from_utf8(&source).is_err() {
        return Err(Error::new("invalid-entry", "is not UTF-8").file(main_path));
    }
    Ok(())
}

fn validate_shader(folder: &Path, shader: &shaders::Shader) -> Result<(), Error> {
    let path = folder.join(&shader.file);
    let metadata = path.symlink_metadata().ok().filter(|metadata| metadata.is_file());
    let Some(metadata) = metadata else {
        return Err(Error::new("missing-shader", "is not in the package")
            .file(shader.file.clone())
            .field(format!("dupin.shaders.{}.file", shader.name))
            .hint("Commit the shader's .wgsl file at the path `file` names."));
    };
    if metadata.len() > shaders::MAX_SHADER_BYTES {
        return Err(Error::new(
            "invalid-shader",
            format!("is larger than {} KiB", shaders::MAX_SHADER_BYTES / 1024),
        )
        .file(shader.file.clone()));
    }
    let source = std::fs::read(&path)
        .map_err(|error| Error::io("io-error", format!("read {}", shader.file), error))?;
    if std::str::from_utf8(&source).is_err() {
        return Err(Error::new("invalid-shader", "is not UTF-8").file(shader.file.clone()));
    }
    Ok(())
}

fn copy_folder(folder: &Path, stage: &Stage) -> Result<(), Error> {
    let metadata = folder.metadata().map_err(|error| {
        Error::new(
            "invalid-source",
            format!("{} can't be read: {error}", folder.display()),
        )
    })?;
    if !metadata.is_dir() {
        return Err(Error::new(
            "invalid-source",
            format!("{} is not a folder", folder.display()),
        ));
    }
    let mut files = Vec::new();
    collect(folder, "", &mut files)?;
    let mut listing = Listing::new();
    for (path, size, _) in &files {
        listing.add(path, *size)?;
    }
    for (path, _, executable) in &files {
        let bytes = std::fs::read(folder.join(path))
            .map_err(|error| Error::io("io-error", format!("read {path}"), error))?;
        stage.write(path, &bytes, *executable)?;
    }
    Ok(())
}

fn collect(dir: &Path, prefix: &str, files: &mut Vec<(String, u64, bool)>) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    let entries = std::fs::read_dir(dir)
        .map_err(|error| Error::io("io-error", format!("read {}", dir.display()), error))?;
    for entry in entries {
        let entry = entry.map_err(|error| Error::io("io-error", format!("read {}", dir.display()), error))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::new("invalid-package-path", "a file name isn't UTF-8"))?;
        if name == ".git" || (prefix.is_empty() && name == "node_modules") {
            continue;
        }
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let metadata = entry
            .path()
            .symlink_metadata()
            .map_err(|error| Error::io("io-error", format!("read {path}"), error))?;
        if metadata.is_dir() {
            tree::check_path(&path)?;
            collect(&entry.path(), &path, files)?;
        } else if metadata.is_file() {
            files.push((path, metadata.len(), metadata.permissions().mode() & 0o111 != 0));
        } else {
            return Err(
                Error::new("invalid-package-path", "is a symbolic link or a special file")
                    .file(path)
                    .hint("Replace the link with the file it points to."),
            );
        }
        if files.len() > tree::MAX_FILES {
            return Err(Error::new(
                "package-too-large",
                format!("has more than {} files", tree::MAX_FILES),
            ));
        }
    }
    Ok(())
}
