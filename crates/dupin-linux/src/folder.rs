use std::cmp::Reverse;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};

use dupin_core::{Item, Provider, ProviderError, Request};

use crate::kinds::Rows;

pub struct FolderProvider {
    rows: Rows,
}

impl FolderProvider {
    pub fn new(rows: Rows) -> Self {
        Self { rows }
    }
}

struct Entry {
    path: PathBuf,
    name: String,
    folder: bool,
    score: Option<i32>,
    matched: Vec<usize>,
}

impl Provider for FolderProvider {
    fn search(&self, request: &Request, emit: &mut dyn FnMut(Vec<Item>)) -> Result<(), ProviderError> {
        let Some(folder) = &request.folder else {
            return Ok(());
        };
        let filter = request.query.trim();
        let stages = self.rows.filters.current();
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(folder).map_err(|_| ProviderError)? {
            if request.is_cancelled() {
                return Ok(());
            }
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && !filter.starts_with('.') {
                continue;
            }
            entries.push(Entry {
                folder: is_folder(&entry),
                path: entry.path(),
                name,
                score: None,
                matched: Vec::new(),
            });
        }
        if !filter.is_empty() {
            let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
            let found = stages.batch_matches(filter, &names).unwrap_or_else(|| {
                names
                    .iter()
                    .map(|name| stages.matcher.score(filter, name))
                    .collect()
            });
            entries = entries
                .into_iter()
                .zip(found)
                .filter_map(|(entry, found)| {
                    let found = found?;
                    Some(Entry {
                        score: Some(found.score),
                        matched: found.positions,
                        ..entry
                    })
                })
                .collect();
        }
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        match stages.batch_order(&names) {
            Some(order) => {
                let mut slots: Vec<_> = entries.into_iter().map(Some).collect();
                entries = order
                    .into_iter()
                    .filter_map(|index| slots[index].take())
                    .collect();
            }
            None => {
                if stages.sorter == dupin_core::filter::Sorter::Title {
                    entries.iter_mut().for_each(|entry| entry.score = None);
                }
                entries.sort_by_cached_key(|entry| {
                    (Reverse(entry.score), !entry.folder, entry.name.to_lowercase())
                });
            }
        }
        if stages.ordered() {
            entries.iter_mut().for_each(|entry| entry.score = None);
        }
        emit(
            entries
                .into_iter()
                .take(request.limit)
                .map(|entry| item(&self.rows.kinds, entry))
                .collect(),
        );
        Ok(())
    }
}

fn item(kinds: &dupin_core::kind::Kinds, entry: Entry) -> Item {
    let mut item = kinds.file(entry.path, entry.name, entry.matched, entry.folder);
    if let dupin_core::View::Text { subtitle, .. } = &mut item.view {
        subtitle.clear();
    }
    item.score = entry.score;
    item
}

fn is_folder(entry: &DirEntry) -> bool {
    let path = entry.path();
    match entry.file_type() {
        Ok(kind) if kind.is_symlink() => path.is_dir(),
        Ok(kind) => kind.is_dir(),
        Err(_) => false,
    }
}

pub fn browsable(path: &Path) -> Option<PathBuf> {
    path.is_dir().then(|| path.to_owned())
}
