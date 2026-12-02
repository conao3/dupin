use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dupin_core::kind::Kinds;
use dupin_core::{Item, Provider, ProviderError, Request, session::RecentHistory};

use crate::AppsProvider;

pub struct RecentProvider {
    apps: Arc<AppsProvider>,
    history: RecentHistory,
    kinds: Kinds,
}

impl RecentProvider {
    pub fn new(apps: Arc<AppsProvider>, history: RecentHistory, kinds: Kinds) -> Self {
        Self { apps, history, kinds }
    }
}

impl Provider for RecentProvider {
    fn search(&self, request: &Request, emit: &mut dyn FnMut(Vec<Item>)) -> Result<(), ProviderError> {
        if !request.query.trim().is_empty() || request.limit == 0 || request.is_cancelled() {
            return Ok(());
        }
        let ids = pinned_first(self.apps.pinned(), self.history.ranked_ids());
        if ids.is_empty() {
            return Ok(());
        }
        let apps = self.apps.catalog_items();
        let items = collect_items(&self.kinds, &ids, &apps, request.limit, || request.is_cancelled());
        if !items.is_empty() && !request.is_cancelled() {
            emit(items);
        }
        Ok(())
    }
}

fn pinned_first(pinned: Vec<PathBuf>, ranked: Vec<String>) -> Vec<String> {
    let pinned: Vec<String> = pinned
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let rest: Vec<String> = ranked.into_iter().filter(|id| !pinned.contains(id)).collect();
    pinned.into_iter().chain(rest).collect()
}

fn collect_items(
    kinds: &Kinds,
    ids: &[String],
    apps: &HashMap<PathBuf, Item>,
    limit: usize,
    cancelled: impl Fn() -> bool,
) -> Vec<Item> {
    ids.iter()
        .take_while(|_| !cancelled())
        .filter_map(|id| {
            let path = Path::new(id);
            if !path.is_absolute() || !path.exists() {
                return None;
            }
            if let Some(item) = apps.get(path) {
                return Some(item.clone());
            }
            if path.extension().is_some_and(|extension| extension == "desktop") {
                return None;
            }
            let title = path.file_name()?.to_string_lossy().into_owned();
            Some(crate::kinds::file(kinds, path.to_owned(), title, Vec::new()))
        })
        .take(limit)
        .collect()
}
