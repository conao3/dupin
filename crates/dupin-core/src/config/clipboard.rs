use serde::{Deserialize, Serialize};

/// The clipboard history. Off by default: it records what you copy, which can be private.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, try_from = "ClipboardValues")]
pub struct Clipboard {
    pub enabled: bool,
    pub max_entries: usize,
    /// Larger copies are skipped rather than truncated, so a copied-back entry is never partial.
    max_entry_bytes: usize,
    /// How long an entry is kept after it was copied.
    pub retention: Retention,
    pub include_images: bool,
    pub include_files: bool,
    /// The largest image kept, after converting it to PNG.
    max_image_bytes: usize,
    /// Bundle identifiers that replace the default exclusions outright, when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    ignored_apps: Option<Vec<String>>,
    /// Bundle identifiers excluded besides the defaults.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    add_ignored_apps: Vec<String>,
    /// Default exclusions turned off.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    remove_ignored_apps: Vec<String>,
}

/// The bundle identifiers and settings labels of apps ignored by default.
pub const DEFAULT_IGNORED_CLIPBOARD_APPS: &[(&str, &str)] = &[
    ("com.apple.keychainaccess", "Keychain Access"),
    ("com.apple.Passwords", "Apple Passwords"),
    ("com.1password.1password", "1Password"),
    ("com.agilebits.onepassword7", "1Password 7"),
    ("com.bitwarden.desktop", "Bitwarden"),
];

fn default_ignored_apps() -> impl Iterator<Item = &'static str> {
    DEFAULT_IGNORED_CLIPBOARD_APPS.iter().map(|(id, _)| *id)
}

const CLIPBOARD_ENTRIES: std::ops::RangeInclusive<usize> = 1..=10_000;
const CLIPBOARD_ENTRY_BYTES: std::ops::RangeInclusive<usize> = 1024..=1024 * 1024;
const CLIPBOARD_IMAGE_BYTES: std::ops::RangeInclusive<usize> = 64 * 1024..=32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Retention {
    #[serde(rename = "1d")]
    Day,
    #[default]
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
    #[serde(rename = "90d")]
    Quarter,
    #[serde(rename = "forever")]
    Forever,
}

impl Clipboard {
    /// Apps whose copies are never read, which every extension follows too: the defaults, or
    /// `ignored_apps` in their place, less `remove_ignored_apps`, plus `add_ignored_apps`.
    pub fn ignored_apps(&self) -> Vec<String> {
        let base: Vec<&str> = match &self.ignored_apps {
            Some(apps) => apps.iter().map(String::as_str).collect(),
            None => default_ignored_apps().collect(),
        };
        let mut apps: Vec<String> = Vec::new();
        for id in base
            .into_iter()
            .filter(|id| !self.remove_ignored_apps.iter().any(|removed| removed == id))
            .chain(self.add_ignored_apps.iter().map(String::as_str))
        {
            if !apps.iter().any(|app| app == id) {
                apps.push(id.to_owned());
            }
        }
        apps
    }

    /// Excludes or includes one app, recording the whole list as changes to the defaults, in
    /// place of any `ignored_apps`, so exclusions added to the defaults later still apply.
    pub fn set_app_ignored(&mut self, id: &str, ignored: bool) {
        let mut apps = self.ignored_apps();
        apps.retain(|app| app != id);
        if ignored {
            apps.push(id.to_owned());
        }
        self.ignored_apps = None;
        self.remove_ignored_apps = default_ignored_apps()
            .filter(|default| !apps.iter().any(|app| app == default))
            .map(str::to_owned)
            .collect();
        self.add_ignored_apps = apps
            .into_iter()
            .filter(|app| !default_ignored_apps().any(|default| default == app))
            .collect();
    }

    pub fn max_entry_bytes(&self) -> usize {
        self.max_entry_bytes
    }

    pub fn max_image_bytes(&self) -> usize {
        self.max_image_bytes
    }
}

impl Retention {
    pub const ALL: [Retention; 5] = [
        Retention::Day,
        Retention::Week,
        Retention::Month,
        Retention::Quarter,
        Retention::Forever,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Retention::Day => "1 day",
            Retention::Week => "7 days",
            Retention::Month => "30 days",
            Retention::Quarter => "90 days",
            Retention::Forever => "Forever",
        }
    }
}

impl Default for Clipboard {
    fn default() -> Self {
        Self {
            enabled: false,
            max_entries: 200,
            max_entry_bytes: 64 * 1024,
            retention: Retention::default(),
            include_images: true,
            include_files: true,
            max_image_bytes: 4 * 1024 * 1024,
            ignored_apps: None,
            add_ignored_apps: Vec::new(),
            remove_ignored_apps: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ClipboardValues {
    enabled: bool,
    max_entries: usize,
    max_entry_bytes: usize,
    retention: Retention,
    include_images: bool,
    include_files: bool,
    max_image_bytes: usize,
    ignored_apps: Option<Vec<String>>,
    add_ignored_apps: Vec<String>,
    remove_ignored_apps: Vec<String>,
}

impl Default for ClipboardValues {
    fn default() -> Self {
        let Clipboard {
            enabled,
            max_entries,
            max_entry_bytes,
            retention,
            include_images,
            include_files,
            max_image_bytes,
            ignored_apps,
            add_ignored_apps,
            remove_ignored_apps,
        } = Clipboard::default();
        Self {
            enabled,
            max_entries,
            max_entry_bytes,
            retention,
            include_images,
            include_files,
            max_image_bytes,
            ignored_apps,
            add_ignored_apps,
            remove_ignored_apps,
        }
    }
}

impl TryFrom<ClipboardValues> for Clipboard {
    type Error = String;
    fn try_from(v: ClipboardValues) -> Result<Self, String> {
        if !CLIPBOARD_ENTRIES.contains(&v.max_entries)
            || !CLIPBOARD_ENTRY_BYTES.contains(&v.max_entry_bytes)
            || !CLIPBOARD_IMAGE_BYTES.contains(&v.max_image_bytes)
        {
            return Err(format!(
                "clipboard limits out of range: max_entries {}..={}, max_entry_bytes {}..={}, max_image_bytes {}..={}",
                CLIPBOARD_ENTRIES.start(),
                CLIPBOARD_ENTRIES.end(),
                CLIPBOARD_ENTRY_BYTES.start(),
                CLIPBOARD_ENTRY_BYTES.end(),
                CLIPBOARD_IMAGE_BYTES.start(),
                CLIPBOARD_IMAGE_BYTES.end(),
            ));
        }
        Ok(Self {
            enabled: v.enabled,
            max_entries: v.max_entries,
            max_entry_bytes: v.max_entry_bytes,
            retention: v.retention,
            include_images: v.include_images,
            include_files: v.include_files,
            max_image_bytes: v.max_image_bytes,
            ignored_apps: v.ignored_apps,
            add_ignored_apps: v.add_ignored_apps,
            remove_ignored_apps: v.remove_ignored_apps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Clipboard, DEFAULT_IGNORED_CLIPBOARD_APPS, Retention};
    use crate::config::Config;

    #[test]
    fn clipboard_history_is_off_by_default_and_round_trips() {
        let defaults = Config::parse("").unwrap().clipboard;
        assert!(!defaults.enabled);
        assert_eq!(defaults, Clipboard::default());
        assert_eq!(defaults.retention, Retention::Week);
        assert!(defaults.include_images && defaults.include_files);
        assert_eq!(
            defaults.ignored_apps(),
            DEFAULT_IGNORED_CLIPBOARD_APPS
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>()
        );

        let config = Config::parse(
            "[clipboard]\nenabled = true\nmax_entries = 50\nmax_entry_bytes = 4096\nretention = \"forever\"\ninclude_images = false\ninclude_files = false\nmax_image_bytes = 65536\nignored_apps = [\"com.example.vault\"]",
        )
        .unwrap();
        assert!(config.clipboard.enabled);
        assert_eq!(config.clipboard.max_entries, 50);
        assert_eq!(config.clipboard.max_entry_bytes, 4096);
        assert_eq!(config.clipboard.retention, Retention::Forever);
        assert!(!config.clipboard.include_images && !config.clipboard.include_files);
        assert_eq!(config.clipboard.max_image_bytes, 65536);
        assert_eq!(config.clipboard.ignored_apps(), ["com.example.vault"]);
        assert_eq!(Config::parse(&toml::to_string(&config).unwrap()).unwrap(), config);
        let encoded = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&encoded).unwrap(), config);
    }

    #[test]
    fn exclusion_changes_are_kept_apart_from_the_defaults() {
        let mut config = Config::default();
        config.clipboard.set_app_ignored("org.example.vault", true);
        config.clipboard.set_app_ignored("org.example.vault", true);
        config.clipboard.set_app_ignored("com.apple.Passwords", false);
        config.clipboard.set_app_ignored("com.bitwarden.desktop", false);
        config.clipboard.set_app_ignored("com.bitwarden.desktop", true);
        let written = toml::to_string(&config).unwrap();
        assert!(
            written.contains(
                "add_ignored_apps = [\"org.example.vault\"]\nremove_ignored_apps = [\"com.apple.Passwords\"]\n"
            ),
            "{written}"
        );
        assert!(!written.contains("\nignored_apps"), "{written}");
        assert_eq!(Config::parse(&written).unwrap(), config);
        assert_eq!(
            config.clipboard.ignored_apps(),
            [
                "com.apple.keychainaccess",
                "com.1password.1password",
                "com.agilebits.onepassword7",
                "com.bitwarden.desktop",
                "org.example.vault",
            ]
        );

        config.clipboard.set_app_ignored("org.example.vault", false);
        config.clipboard.set_app_ignored("com.apple.Passwords", true);
        assert_eq!(config.clipboard, Clipboard::default());
    }

    #[test]
    fn an_explicit_ignored_apps_replaces_the_defaults_until_settings_changes_one() {
        let mut config = Config::parse(
            "[clipboard]\nignored_apps = [\"com.example.vault\"]\nadd_ignored_apps = [\"org.example.notes\"]",
        )
        .unwrap();
        assert_eq!(
            config.clipboard.ignored_apps(),
            ["com.example.vault", "org.example.notes"]
        );
        config.clipboard.set_app_ignored("com.example.vault", false);
        config.clipboard.set_app_ignored("com.apple.Passwords", true);
        assert_eq!(
            config.clipboard.ignored_apps(),
            ["com.apple.Passwords", "org.example.notes"]
        );
        let written = toml::to_string(&config).unwrap();
        assert!(!written.contains("\nignored_apps"), "{written}");
        assert_eq!(Config::parse(&written).unwrap(), config);
        let encoded = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&encoded).unwrap(), config);

        let empty = Config::parse("[clipboard]\nignored_apps = []").unwrap();
        assert!(empty.clipboard.ignored_apps().is_empty());
    }

    #[test]
    fn retention_reads_every_documented_period() {
        for (value, retention) in [
            ("1d", Retention::Day),
            ("7d", Retention::Week),
            ("30d", Retention::Month),
            ("90d", Retention::Quarter),
            ("forever", Retention::Forever),
        ] {
            let config = Config::parse(&format!("[clipboard]\nretention = \"{value}\"")).unwrap();
            assert_eq!(config.clipboard.retention, retention);
            assert_eq!(
                serde_json::to_value(retention).unwrap(),
                value,
                "the package reads it as written"
            );
        }
        assert_eq!(Retention::ALL.len(), 5);
    }

    #[test]
    fn clipboard_limits_and_unknown_keys_are_rejected() {
        for field in [
            "max_entries = 0",
            "max_entries = 10001",
            "max_entry_bytes = 1023",
            "max_entry_bytes = 1048577",
            "max_entries = -1",
            "max_image_bytes = 65535",
            "max_image_bytes = 33554433",
            "retention = \"2d\"",
            "retention = 7",
            "history = true",
        ] {
            assert!(
                Config::parse(&format!("[clipboard]\n{field}")).is_err(),
                "{field}"
            );
        }
    }
}
