use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use snapshot::{Snapshot, debounce_events};
use stream::Stream;

mod snapshot;
mod stream;

pub struct PathWatcher {
    stream: Option<Stream>,
    debounce: Option<std::thread::JoinHandle<()>>,
}

#[derive(Clone, Copy)]
enum Scope {
    Recursive,
    Tree,
    Directory,
    Entries,
}

impl PathWatcher {
    pub(crate) fn start(
        roots: Vec<PathBuf>,
        extra_paths: impl Fn(&[PathBuf]) -> Vec<PathBuf> + Send + 'static,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, &'static str> {
        let roots = roots.into_iter().map(|path| (path, Scope::Recursive)).collect();
        Self::start_with_scope(roots, extra_paths, move |_| changed())
    }

    pub fn start_scoped(
        shallow: Vec<PathBuf>,
        recursive: Vec<PathBuf>,
        files: impl Fn() -> Vec<PathBuf> + Send + 'static,
        changed: impl Fn(bool) + Send + Sync + 'static,
    ) -> Result<Self, &'static str> {
        let roots = shallow
            .into_iter()
            .map(|path| (path, Scope::Directory))
            .chain(recursive.into_iter().map(|path| (path, Scope::Tree)))
            .collect();
        Self::start_with_scope(roots, move |_| files(), changed)
    }

    pub fn start_entries(
        roots: Vec<PathBuf>,
        changed: impl Fn(bool) + Send + Sync + 'static,
    ) -> Result<Self, &'static str> {
        let roots = roots.into_iter().map(|path| (path, Scope::Entries)).collect();
        Self::start_with_scope(
            roots,
            |roots| {
                roots
                    .iter()
                    .filter_map(|root| fs::read_dir(root).ok())
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .collect()
            },
            changed,
        )
    }

    fn start_with_scope(
        roots: Vec<(PathBuf, Scope)>,
        extra_paths: impl Fn(&[PathBuf]) -> Vec<PathBuf> + Send + 'static,
        changed: impl Fn(bool) + Send + Sync + 'static,
    ) -> Result<Self, &'static str> {
        let watched_roots: Vec<_> = roots.iter().map(|(path, _)| path.clone()).collect();
        let snapshot = move || Snapshot::read(&watched_roots, extra_paths(&watched_roots));
        let initial = snapshot();
        let (events, received) = mpsc::channel();
        let debounce = std::thread::Builder::new()
            .name("dupin-path-watch-debounce".into())
            .spawn(move || debounce_events(received, snapshot, initial, changed))
            .map_err(|_| "could not spawn path watcher debounce")?;
        match Stream::start(roots, events) {
            Ok(stream) => Ok(Self {
                stream: Some(stream),
                debounce: Some(debounce),
            }),
            Err(error) => {
                let _ = debounce.join();
                Err(error)
            }
        }
    }
}

impl Drop for PathWatcher {
    fn drop(&mut self) {
        drop(self.stream.take());
        if let Some(debounce) = self.debounce.take() {
            let _ = debounce.join();
        }
    }
}

pub fn canonical_root(root: &Path) -> PathBuf {
    let mut existing = root;
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else { break };
        tail.push(name.to_owned());
        let Some(parent) = existing.parent() else { break };
        existing = parent;
    }
    let mut path = fs::canonicalize(existing).unwrap_or_else(|_| existing.to_owned());
    for name in tail.iter().rev() {
        path.push(name);
    }
    path
}
