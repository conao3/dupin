use std::cmp::Reverse;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};

use dupin_core::{Item, Provider, ProviderError, Request};
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL, NSURLNameKey};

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
    let directory = match entry.file_type() {
        Ok(kind) if kind.is_symlink() => path.is_dir(),
        Ok(kind) => kind.is_dir(),
        Err(_) => false,
    };
    directory && !is_package(&path)
}

pub fn browsable(path: &Path) -> Option<PathBuf> {
    if !path.is_dir() || is_package(path) {
        return None;
    }
    let (Some(parent), Some(name)) = (path.parent(), disk_name(path)) else {
        return Some(path.to_path_buf());
    };
    Some(parent.join(name))
}

fn disk_name(path: &Path) -> Option<String> {
    path.file_name()?;
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let mut value = None;
        // SAFETY: NSURLNameKey is a valid resource key whose value is an NSString.
        unsafe { url.getResourceValue_forKey_error(&mut value, NSURLNameKey) }.ok()?;
        let name: Retained<NSString> = value?.downcast().ok()?;
        Some(name.to_string())
    })
}

pub(crate) fn is_package(path: &Path) -> bool {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace().isFilePackageAtPath(&NSString::from_str(&path.to_string_lossy()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("dupin-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["beta", "Alpha", ".git", "Tool.app/Contents"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in ["alpha.txt", "zeta.md", ".hidden"] {
            std::fs::write(root.join(file), "").unwrap();
        }
        root
    }

    fn list(folder: &Path, query: &str) -> Vec<Item> {
        let mut request = Request::detached(query, 100);
        request.folder = Some(folder.to_path_buf());
        let mut items = Vec::new();
        FolderProvider::new(Rows::native())
            .search(&request, &mut |batch| items.extend(batch))
            .unwrap();
        items
    }

    fn titles(items: &[Item]) -> Vec<&str> {
        items.iter().map(Item::display_title).collect()
    }

    #[test]
    fn lists_folders_first_then_by_name_without_hidden_entries() {
        let root = fixture("listing");
        let items = list(&root, "");
        assert_eq!(
            titles(&items),
            ["Alpha", "beta", "alpha.txt", "Tool.app", "zeta.md"]
        );
        let browsable = |title: &str| {
            items
                .iter()
                .find(|item| item.display_title() == title)
                .unwrap()
                .action("browse")
                .is_some()
        };
        assert!(browsable("beta"));
        assert!(!browsable("Tool.app"), "a package opens rather than browses");
        assert!(!browsable("alpha.txt"));
        assert_eq!(super::browsable(&root.join("beta")), Some(root.join("beta")));
        assert_eq!(
            super::browsable(&root.join("Tool.app")),
            None,
            "a typed path skips packages too"
        );
        assert_eq!(super::browsable(&root.join("alpha.txt")), None);
        if root.join("alpha").is_dir() {
            assert_eq!(super::browsable(&root.join("alpha")), Some(root.join("Alpha")));
        }
        std::fs::create_dir(root.join("e\u{301}te\u{301}")).unwrap();
        if root.join("\u{e9}t\u{e9}").is_dir() {
            assert_eq!(
                super::browsable(&root.join("\u{e9}t\u{e9}")),
                Some(root.join("e\u{301}te\u{301}")),
                "a composed name finds the decomposed one on disk"
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_query_filters_fuzzily_and_a_leading_dot_shows_hidden_entries() {
        let root = fixture("filter");
        assert_eq!(titles(&list(&root, "alp")), ["Alpha", "alpha.txt"]);
        assert_eq!(titles(&list(&root, ".h")), [".hidden"]);
        assert!(list(&root, "zz").is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_folder_fails_and_no_folder_lists_nothing() {
        let mut request = Request::detached("", 10);
        request.folder = Some("/nonexistent/dupin".into());
        let provider = FolderProvider::new(Rows::native());
        assert!(provider.search(&request, &mut |_| {}).is_err());
        request.folder = None;
        assert!(provider.search(&request, &mut |_| unreachable!()).is_ok());
    }
}
