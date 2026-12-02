mod advanced;
mod aliases;
mod calculator;
mod calendar;
mod clipboard;
mod dictionary;
mod extensions;
mod files;
mod hotkeys;
mod panel;
mod snippets;
mod sync;
mod telemetry;
mod theme;
mod updates;
mod web;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use advanced::{
    Advanced, KindAction, KindActions, KindConfig, Route, Routes, SourceStages, contribution,
};
use aliases::check_command_name;
pub use aliases::{AliasTarget, Aliases, MAX_ALIASES, check_alias};
pub use calendar::Calendar;
pub use clipboard::{Clipboard, DEFAULT_IGNORED_CLIPBOARD_APPS, Retention};
pub use hotkeys::{Address, HotkeyTarget};
pub use panel::{DisplaySelection, InputSource, Position, Rows};
pub use snippets::Snippet;
pub use sync::Sync;
pub use theme::{Backdrop, Colors, DEFAULT_SEARCH_SYMBOL, FontFamily, SearchIcon, Theme};
pub use web::WebSearch;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub hotkey: String,
    pub selection_hotkey: String,
    pub bindings: BTreeMap<String, HotkeyTarget>,
    pub show_recent: bool,
    pub pinned_apps: Vec<String>,
    pub file_limit: usize,
    pub file_demotions: Vec<String>,
    pub dictionary_keywords: Vec<String>,
    #[serde(skip_serializing)]
    pub window_management: Retired,
    pub calculator: bool,
    pub calculator_currency: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_searches: Option<BTreeMap<String, WebSearch>>,
    pub web_fallbacks: Vec<String>,
    pub snippets: BTreeMap<String, Snippet>,
    pub snippet_keywords: Vec<String>,
    pub snippet_paste: bool,
    pub display: DisplaySelection,
    pub position: Position,
    pub rows: Rows,
    pub input_source: InputSource,
    pub up_key: String,
    pub down_key: String,
    pub auto_update: bool,
    pub telemetry: bool,
    pub system_automation: bool,
    pub backdrop: Backdrop,
    pub extensions: bool,
    pub theme: Theme,
    pub calendar: Calendar,
    pub clipboard: Clipboard,
    #[serde(skip_serializing_if = "Sync::is_empty")]
    pub sync: Sync,
    #[serde(skip_serializing_if = "Aliases::is_empty")]
    pub aliases: Aliases,
    #[serde(skip_serializing_if = "Advanced::is_empty")]
    pub advanced: Advanced,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hotkey: hotkeys::DEFAULT_HOTKEY.into(),
            selection_hotkey: String::new(),
            bindings: BTreeMap::new(),
            show_recent: false,
            pinned_apps: Vec::new(),
            file_limit: files::DEFAULT_LIMIT,
            file_demotions: files::default_demotions(),
            dictionary_keywords: dictionary::default_keywords(),
            display: DisplaySelection::default(),
            window_management: Retired,
            calculator: calculator::DEFAULT_ENABLED,
            calculator_currency: calculator::DEFAULT_CURRENCY,
            web_searches: None,
            web_fallbacks: Vec::new(),
            snippets: BTreeMap::new(),
            snippet_keywords: snippets::default_keywords(),
            snippet_paste: snippets::DEFAULT_PASTE,
            position: Position::default(),
            rows: Rows::default(),
            input_source: InputSource::default(),
            up_key: String::new(),
            down_key: String::new(),
            auto_update: updates::DEFAULT_ENABLED,
            telemetry: telemetry::DEFAULT_ENABLED,
            system_automation: false,
            backdrop: Backdrop::default(),
            extensions: extensions::DEFAULT_ENABLED,
            theme: Theme::default(),
            calendar: Calendar::default(),
            clipboard: Clipboard::default(),
            sync: Sync::default(),
            aliases: Aliases::default(),
            advanced: Advanced::default(),
        }
    }
}

impl Config {
    pub fn parse(src: &str) -> Result<Config, toml::de::Error> {
        toml::from_str(src)
    }
}

const SHARED_KEYS: &[&str] = &[
    "show_recent",
    "file_limit",
    "file_demotions",
    "dictionary_keywords",
    "calculator",
    "calculator_currency",
    "web_searches",
    "web_fallbacks",
    "snippet_keywords",
    "theme",
    "aliases",
    "advanced",
];

pub fn is_shared(key: &str) -> bool {
    SHARED_KEYS.contains(&key)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Retired;

impl<'de> Deserialize<'de> for Retired {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer).map(|_| Self)
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn rejects_unknown_keys() {
        assert!(Config::parse("hotkye = \"alt+space\"").is_err());
    }

    #[test]
    fn a_retired_key_loads_and_is_never_written() {
        let config = Config::parse("window_management = true\nshow_recent = true").unwrap();
        assert!(config.show_recent);
        assert_eq!(config, Config::parse("show_recent = true").unwrap());
        assert!(!toml::to_string(&config).unwrap().contains("window_management"));
    }

    #[test]
    fn every_shared_key_is_a_key_and_the_device_local_ones_stay_local() {
        let written = toml::Table::try_from(Config {
            web_searches: Some(Default::default()),
            aliases: super::Aliases::default(),
            ..Config::default()
        })
        .unwrap();
        for key in super::SHARED_KEYS {
            assert!(
                written.contains_key(*key) || ["aliases", "advanced"].contains(key),
                "{key} isn't a key of config.toml"
            );
        }
        for key in [
            "hotkey",
            "selection_hotkey",
            "bindings",
            "display",
            "position",
            "rows",
            "input_source",
            "backdrop",
            "calendar",
            "system_automation",
            "snippet_paste",
            "extensions",
            "clipboard",
            "auto_update",
            "telemetry",
            "snippets",
            "a key added later",
        ] {
            assert!(!super::is_shared(key), "{key} must stay on this Mac");
        }
    }
}
