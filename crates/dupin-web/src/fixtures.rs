use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use dupin_core::catalogue::{Catalogue, Change, Entry, Limits, Matching};
use dupin_core::kind::Kinds;
use dupin_core::{Action, Item, ItemAction, View};
use serde::Deserialize;

#[derive(Deserialize)]
struct AppCorpus {
    apps: BTreeMap<String, Vec<String>>,
    names: BTreeMap<String, Vec<String>>,
}

pub(crate) fn apps() -> Catalogue {
    let corpus: AppCorpus = toml::from_str(include_str!("../../../scripts/search-quality/corpus.toml"))
        .expect("valid search quality corpus");
    let kinds = Kinds::native(Vec::new());
    let mut entries: Vec<_> = corpus
        .apps
        .iter()
        .flat_map(|(folder, names)| {
            names.iter().map(|name| {
                let path = Path::new(folder).join(format!("{name}.app"));
                let item = kinds.app(path, name.clone(), Vec::new());
                let aliases = corpus.names.get(name).cloned().unwrap_or_default();
                entry(item, aliases)
            })
        })
        .collect();
    entries.sort_by(|a, b| a.item.display_title().cmp(b.item.display_title()));
    catalogue(entries)
}

pub(crate) struct Shader {
    pub title: &'static str,
    pub module: Arc<str>,
}

pub(crate) fn shaders() -> Vec<Shader> {
    let examples = dupin_shader::EXAMPLES
        .iter()
        .map(|(_, title, source)| (*title, *source));
    std::iter::once(("Flow", dupin_shader::FLOW))
        .chain(examples)
        .filter_map(|(title, source)| {
            let module = dupin_shader::compile(source, dupin_shader::naga_only).ok()?;
            Some(Shader { title, module })
        })
        .collect()
}

pub(crate) fn shader_rows(shaders: &[Shader]) -> Catalogue {
    catalogue(
        shaders
            .iter()
            .map(|shader| {
                let path = format!("{}.wgsl", shader.title);
                let mut item = Item::path(path.clone().into(), shader.title.to_owned(), Vec::new());
                item.view = View::Text {
                    title: shader.title.to_owned(),
                    subtitle: String::new(),
                };
                item.icon = None;
                item.actions =
                    vec![ItemAction::new("open", "Play entrance", Action::Open(path.into())).keep_open()];
                item.alternate = None;
                entry(item, Vec::new())
            })
            .collect(),
    )
}

fn entry(item: Item, aliases: Vec<String>) -> Entry {
    Entry {
        item,
        aliases,
        keywords: Vec::new(),
        section: None,
        detail: None,
        web_search: None,
        match_text: None,
        time: None,
        file: None,
        file_actions: Vec::new(),
        accessories: Vec::new(),
    }
}

fn catalogue(entries: Vec<Entry>) -> Catalogue {
    let mut catalogue = Catalogue::new(Matching::Fuzzy);
    let limits = Limits {
        rows: entries.len(),
        bytes: usize::MAX,
    };
    catalogue
        .apply(Change::Reset(entries), limits)
        .expect("unique fixture rows");
    catalogue
}
