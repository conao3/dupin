use std::path::PathBuf;

use crate::platform::PathWatcher;

pub(crate) type Changed = Box<dyn Fn(bool) + Send + Sync>;

pub(crate) type Files = Box<dyn Fn() -> Vec<PathBuf> + Send>;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Roots {
    Entries(PathBuf),
    Trees {
        shallow: Vec<PathBuf>,
        recursive: Vec<PathBuf>,
    },
}

pub(crate) trait Source: Send + 'static {
    fn watch(&mut self, roots: &Roots, files: Files, changed: Changed)
    -> Result<Box<dyn Send>, &'static str>;
}

pub(crate) struct FsEvents;

impl Source for FsEvents {
    fn watch(
        &mut self,
        roots: &Roots,
        files: Files,
        changed: Changed,
    ) -> Result<Box<dyn Send>, &'static str> {
        let watcher = match roots {
            Roots::Entries(directory) => PathWatcher::start_entries(vec![directory.clone()], changed),
            Roots::Trees { shallow, recursive } => {
                PathWatcher::start_scoped(shallow.clone(), recursive.clone(), files, changed)
            }
        }?;
        Ok(Box::new(watcher))
    }
}

pub(crate) struct Unwatched;

impl Source for Unwatched {
    fn watch(&mut self, _: &Roots, _: Files, _: Changed) -> Result<Box<dyn Send>, &'static str> {
        Ok(Box::new(()))
    }
}

impl<S: Source + ?Sized> Source for Box<S> {
    fn watch(
        &mut self,
        roots: &Roots,
        files: Files,
        changed: Changed,
    ) -> Result<Box<dyn Send>, &'static str> {
        (**self).watch(roots, files, changed)
    }
}

pub(crate) fn launcher() -> Box<dyn Source> {
    if rune::tooling::is_headless() {
        Box::new(Unwatched)
    } else {
        Box::new(FsEvents)
    }
}

#[cfg(test)]
pub(crate) mod manual {
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, Weak};

    use crate::platform::watcher::canonical_root;

    use super::{Changed, Files, Roots, Source};

    #[derive(Clone, Copy)]
    enum Reach {
        Entries,
        Tree,
    }

    struct Root {
        path: PathBuf,
        reach: Reach,
        identity: Option<(u64, u64)>,
    }

    impl Root {
        fn reaches(&self, path: &Path) -> bool {
            self.path.starts_with(path)
                || match self.reach {
                    Reach::Entries => path.parent() == Some(self.path.as_path()),
                    Reach::Tree => path.starts_with(&self.path),
                }
        }
    }

    struct Watched {
        roots: Vec<Root>,
        changed: Changed,
    }

    #[derive(Clone, Default)]
    pub(crate) struct Manual {
        watches: Arc<Mutex<Vec<Weak<Watched>>>>,
    }

    fn identity(path: &Path) -> Option<(u64, u64)> {
        std::fs::metadata(path)
            .ok()
            .map(|metadata| (metadata.dev(), metadata.ino()))
    }

    impl Source for Manual {
        fn watch(
            &mut self,
            roots: &Roots,
            _files: Files,
            changed: Changed,
        ) -> Result<Box<dyn Send>, &'static str> {
            let reached = |path: &Path, reach| {
                let path = canonical_root(path);
                Root {
                    identity: identity(&path),
                    path,
                    reach,
                }
            };
            let roots = match roots {
                Roots::Entries(directory) => vec![reached(directory, Reach::Entries)],
                Roots::Trees { shallow, recursive } => shallow
                    .iter()
                    .map(|root| reached(root, Reach::Entries))
                    .chain(recursive.iter().map(|root| reached(root, Reach::Tree)))
                    .collect(),
            };
            let watched = Arc::new(Watched { roots, changed });
            let mut watches = self.watches.lock().unwrap();
            watches.retain(|watch| watch.strong_count() > 0);
            watches.push(Arc::downgrade(&watched));
            Ok(Box::new(watched))
        }
    }

    impl Manual {
        pub(crate) fn changed(&self, path: &Path) {
            let path = match (path.parent(), path.file_name()) {
                (Some(parent), Some(name)) => canonical_root(parent).join(name),
                _ => canonical_root(path),
            };
            let watches = self.watches.lock().unwrap();
            let mut reported = false;
            for watch in watches.iter().filter_map(Weak::upgrade) {
                if watch.roots.iter().any(|root| root.reaches(&path)) {
                    let moved = watch
                        .roots
                        .iter()
                        .any(|root| identity(&root.path) != root.identity);
                    (watch.changed)(moved);
                    reported = true;
                }
            }
            assert!(reported, "no watch reaches {}", path.display());
        }
    }
}
