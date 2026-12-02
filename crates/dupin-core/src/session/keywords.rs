use std::collections::HashMap;

use crate::{Accessory, Action, CommandId, Item, ItemAction, KeywordEntry, KeywordTarget, Payload, View};

use super::search::Presentation;
use super::{SearchLocation, Session};

const KEYWORDS: &str = "launcher.keywords";
const LIST: &str = "?";
const MAX_SUGGESTIONS: usize = 3;
const LEADING_CHARS: usize = 3;
const MAX_TAGS: usize = 3;
pub(crate) const ACTION: &str = "keyword";

pub(super) fn origin() -> CommandId {
    CommandId::new(KEYWORDS).expect("a valid command ID")
}

struct Suggestion {
    entry: KeywordEntry,
    keyword: String,
    exact: bool,
}

impl Session {
    fn suggests(&self) -> bool {
        !self.search.explicit
            && self.destination.is_none()
            && matches!(self.search.location, SearchLocation::Command)
            && self.search.command == *self.commands.default()
    }

    pub(super) fn suggest(&mut self) {
        self.search.suggestions.clear();
        self.search.leading = 0;
        self.search.presentations.remove(&origin());
        if !self.suggests() {
            return;
        }
        let query = self.search.query.trim();
        if query.is_empty() || query.contains(char::is_whitespace) {
            return;
        }
        let (suggestions, leading) = if query == LIST {
            let listed: Vec<_> = self
                .commands
                .hinted_entries()
                .into_iter()
                .map(|entry| Suggestion {
                    keyword: entry.keywords.first().cloned().unwrap_or_default(),
                    entry,
                    exact: false,
                })
                .collect();
            let leading = listed.len();
            (listed, leading)
        } else {
            matching(self.commands.hinted_entries(), query)
        };
        let mut rows = HashMap::new();
        for suggestion in suggestions {
            let (item, tags) = row(suggestion);
            rows.insert(
                item.id.clone(),
                Presentation {
                    section: None,
                    detail: None,
                    detail_when_selected: false,
                    accessories: tags,
                    form: None,
                },
            );
            self.search.suggestions.push(item);
        }
        self.search.leading = leading;
        if !rows.is_empty() {
            self.search.presentations.insert(origin(), rows);
        }
    }
}

fn matching(entries: Vec<KeywordEntry>, query: &str) -> (Vec<Suggestion>, usize) {
    let starts = |keyword: &str| {
        keyword
            .get(..query.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(query))
    };
    let mut reached = 0;
    let mut suggestions: Vec<Suggestion> = entries
        .into_iter()
        .filter_map(|entry| {
            let keyword = entry
                .keywords
                .iter()
                .filter(|keyword| starts(keyword))
                .min_by_key(|keyword| keyword.len())?
                .clone();
            reached += 1;
            let exact = keyword.len() == query.len();
            if exact && matches!(entry.target, KeywordTarget::Web(_)) {
                return None;
            }
            Some(Suggestion {
                entry,
                keyword,
                exact,
            })
        })
        .collect();
    suggestions.sort_by(|a, b| {
        b.exact
            .cmp(&a.exact)
            .then_with(|| a.keyword.len().cmp(&b.keyword.len()))
            .then_with(|| a.entry.title.cmp(&b.entry.title))
    });
    suggestions.truncate(MAX_SUGGESTIONS);
    let leads = suggestions.first().is_some_and(|first| {
        first.exact
            && (query.chars().count() >= LEADING_CHARS
                || reached == 1
                || matches!(first.entry.target, KeywordTarget::Path(_)))
    });
    (suggestions, usize::from(leads))
}

fn row(suggestion: Suggestion) -> (Item, Vec<Accessory>) {
    let Suggestion { entry, keyword, .. } = suggestion;
    let mut keywords = vec![keyword.clone()];
    keywords.extend(entry.keywords.iter().filter(|other| **other != keyword).cloned());
    if let KeywordTarget::Path(path) = entry.target {
        let mut item = Item::path(path, entry.title, Vec::new());
        item.record_usage = false;
        return (item, vec![Accessory::Tag(keyword)]);
    }
    let tags = keywords
        .iter()
        .take(MAX_TAGS)
        .map(|keyword| Accessory::Tag(keyword_tag(keyword)))
        .chain(entry.shortcut.map(Accessory::Tag))
        .collect();
    let item = Item {
        id: entry.target.to_string(),
        view: View::Text {
            title: entry.title,
            subtitle: entry.subtitle,
        },
        payload: Payload::default(),
        record_usage: false,
        icon: entry.icon,
        matched: Vec::new(),
        completion: None,
        score: None,
        primary: Some(ACTION.into()),
        alternate: None,
        actions: vec![ItemAction::new(ACTION, "Use Keyword", Action::Keyword(keyword))],
    };
    (item, tags)
}

pub fn keyword_tag(keyword: &str) -> String {
    if keyword.is_empty() {
        "Space".into()
    } else {
        format!("{keyword} ␣")
    }
}

#[cfg(test)]
mod tests;
