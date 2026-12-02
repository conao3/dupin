use std::path::PathBuf;

use dupin_core::Item;
use dupin_core::filter::{Sorter, SourceFilters, Stages};
use dupin_core::kind::Kinds;

pub fn native() -> Kinds {
    Kinds::native(Vec::new())
}

pub fn file(kinds: &Kinds, path: PathBuf, title: String, matched: Vec<usize>) -> Item {
    let folder = path.is_dir();
    kinds.file(path, title, matched, folder)
}

#[derive(Clone)]
pub struct Rows {
    pub filters: SourceFilters,
    pub kinds: Kinds,
}

impl Rows {
    pub fn native() -> Self {
        Self {
            filters: SourceFilters::new(Stages::native(dupin_core::filter::fuzzy(), Sorter::Relevance)),
            kinds: native(),
        }
    }
}
