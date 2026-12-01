//! Clipboard exclusions use the same policy for history and extensions.

use std::collections::HashMap;

use dupin_core::Config;
use dupin_core::config::DEFAULT_IGNORED_CLIPBOARD_APPS;
use rune::El;
use rune_kit::{Button, Kit, Switch};

use super::Prefs;
use super::controls::{card, searchable_setting_with_lock, setting};
use crate::icons;

/// The names of the excluded apps the defaults don't list, by bundle identifier, looked up once
/// each, or `None` for one Launch Services doesn't know.
#[derive(Default)]
pub(super) struct AppNames(HashMap<String, Option<String>>);

impl AppNames {
    pub(super) fn reflect(&mut self, config: &Config) {
        for id in added(&config.clipboard.ignored_apps()) {
            self.0.entry(id.clone()).or_insert_with(|| name(id));
        }
    }

    fn get(&self, id: &str) -> Option<&str> {
        self.0.get(id)?.as_deref()
    }
}

fn name(id: &str) -> Option<String> {
    if cfg!(test) || rune::tooling::is_headless() {
        return None;
    }
    dupin_mac::workspace::application_name(id)
}

fn added(ignored: &[String]) -> impl Iterator<Item = &String> {
    ignored.iter().filter(|id| {
        !DEFAULT_IGNORED_CLIPBOARD_APPS
            .iter()
            .any(|(default, _)| id.as_str() == *default)
    })
}

pub(super) fn exclusions(s: &Prefs, k: &Kit) -> El {
    let locked = s.locked("clipboard");
    let mut rows = vec![searchable_setting_with_lock(
        k,
        &icons::SHIELD,
        "Clipboard exclusions",
        Some(
            "Copies from these apps aren't recorded in the history or read by extensions. Existing history is unchanged.",
        ),
        Button::new("Add App…")
            .disabled(locked)
            .on_press(add_app)
            .build(k)
            .key("clipboard-add-app"),
        s.lock_note(locked),
    )];

    let ignored = s.config.clipboard.ignored_apps();
    for &(id, name) in DEFAULT_IGNORED_CLIPBOARD_APPS {
        let excluded = ignored.iter().any(|app| app == id);
        let switch = Switch::new(excluded)
            .label(format!("Exclude {name}"))
            .hide_label()
            .disabled(locked)
            .on_toggle(move |s: &mut Prefs| set_ignored(s, id, !excluded))
            .build(k)
            .key(format!("clipboard-exclude-{id}"));
        rows.push(setting(k, &icons::SHIELD, name, None, switch));
    }

    for id in added(&ignored) {
        let name = s.app_names.get(id);
        let app = id.clone();
        let button = Button::new("Remove")
            .disabled(locked)
            .on_press(move |s: &mut Prefs| set_ignored(s, &app, false))
            .build(k)
            .key(format!("clipboard-unexclude-{id}"))
            .label(format!("Remove clipboard exclusion for {}", name.unwrap_or(id)));
        rows.push(match name {
            Some(name) => setting(k, &icons::SHIELD, name, Some(id), button),
            None => setting(k, &icons::SHIELD, id, None, button),
        });
    }
    card(k, rows).key("clipboard-exclusions")
}

fn add_app(s: &mut Prefs) {
    if s.locked("clipboard") {
        return;
    }
    let Some(path) = super::extensions::pick(
        dupin_mac::pick::Kind::Application,
        "Choose an app whose copies Dupin should ignore",
    ) else {
        return;
    };
    if let Some(id) = dupin_mac::pick::application_id(&path) {
        set_ignored(s, &id, true);
    } else {
        s.set_problem(Some("The selected app has no bundle identifier.".into()));
    }
}

fn set_ignored(s: &mut Prefs, id: &str, ignored: bool) {
    if !s.locked("clipboard") {
        s.set(|config| config.clipboard.set_app_ignored(id, ignored));
        s.app_names.reflect(&s.config);
    }
}
