pub(crate) mod aliases;
pub(super) mod app;
pub(super) mod apps;
pub(super) mod calculator;
pub(super) mod calendar;
pub(super) mod clipboard;
pub(super) mod dictionary;
pub(super) mod extensions;
pub(super) mod files;
mod launcher;
pub(super) mod recent;
mod scripts;
mod settings;
pub(crate) mod snapshots;
pub(super) mod snippets;
pub(super) mod system;
pub(super) mod web;

use crate::platform::privacy::Permission;
use dupin_core::{CommandError, Config};
use dupin_extension_bridge::PackageId;

use crate::commands::{Configure, ConfiguredCommands, Providers};
use crate::extensions::BUNDLED_PREFIX;
use crate::ui::Ui;

pub(super) struct Feature {
    pub configure: fn(&Config, &mut Configure) -> Result<(), CommandError>,
    pub prepare: fn(&Config, &mut Configure),
    pub start: fn(&mut Providers),
    pub reload: fn(&mut Ui, &Config, &mut ConfiguredCommands) -> bool,
    permissions: &'static [PermissionUse],
    bundled: Option<Bundled>,
    pub sources: &'static [Source],
}

pub(super) struct Source {
    pub name: &'static str,
    pub command: &'static str,
    pub matcher: Option<&'static str>,
    pub rows: Option<dupin_broker::RowKind>,
}

impl Feature {
    const EMPTY: Self = Self {
        configure: |_, _| Ok(()),
        prepare: |_, _| {},
        start: |_| {},
        reload: |_, _, _| false,
        permissions: &[],
        bundled: None,
        sources: &[],
    };
}

pub(crate) fn sources() -> impl Iterator<Item = &'static Source> {
    MANIFEST.iter().flat_map(|feature| feature.sources)
}

pub(super) fn source_command(name: &str) -> &'static str {
    sources()
        .find(|source| source.name == name)
        .unwrap_or_else(|| panic!("no feature registers the source {name}"))
        .command
}

#[derive(Clone, Copy)]
pub(super) struct Bundled {
    pub package: &'static str,
    pub command: &'static str,
    pub paste_notice: Option<&'static str>,
    pub enabled: fn(&Config) -> bool,
    pub turn_on: fn(&mut Config),
    pub main_search: bool,
}

pub(crate) fn ported_enabled(package: &str, config: &Config) -> Option<bool> {
    bundled(package).map(|bundled| (bundled.enabled)(config))
}

pub(crate) fn turn_on_ported(package: &str, config: &mut Config) {
    if let Some(bundled) = bundled(package) {
        (bundled.turn_on)(config);
    }
}

pub(crate) const UNAVAILABLE_ROW: &str = "unavailable";

pub(crate) fn answered_by_feature(command: &str, id: &str) -> bool {
    let ported = MANIFEST
        .iter()
        .filter_map(|feature| feature.bundled)
        .any(|bundled| bundled.command == command);
    !ported || (id != UNAVAILABLE_ROW && !crate::extensions::stands_in(id))
}

fn bundled(package: &str) -> Option<Bundled> {
    MANIFEST
        .iter()
        .filter_map(|feature| feature.bundled)
        .find(|bundled| bundled.package == package)
}

pub(crate) fn ported_package(command: &str) -> Option<&'static str> {
    MANIFEST
        .iter()
        .filter_map(|feature| feature.bundled)
        .find(|bundled| bundled.command == command)
        .map(|bundled| bundled.package)
}

pub(crate) fn ported_command(package: &str) -> Option<&'static str> {
    bundled(package).map(|bundled| bundled.command)
}

pub(crate) fn ported_role(package: &str) -> crate::extensions::Role {
    match bundled(package) {
        Some(Bundled {
            main_search: true, ..
        }) => crate::extensions::Role::MainSearch,
        _ => crate::extensions::Role::Keyword,
    }
}

fn shipped(package: &PackageId) -> Option<Bundled> {
    bundled(package.as_str().strip_prefix(BUNDLED_PREFIX)?)
}

pub(crate) fn paste_notice(package: &PackageId) -> Option<&'static str> {
    shipped(package).and_then(|bundled| bundled.paste_notice)
}

pub(crate) fn fills_templates(package: &PackageId) -> bool {
    shipped(package).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Capability {
    Permission(Permission),
    PostEvent,
}

impl Capability {
    pub(super) fn settings_permission(self) -> Permission {
        match self {
            Self::Permission(permission) => permission,
            Self::PostEvent => Permission::Accessibility,
        }
    }
}

pub(super) struct PermissionUse {
    pub capability: Capability,
    pub label: &'static str,
    pub enabled: fn(&Config) -> bool,
    pub request_on_enable: bool,
}

pub(super) const MANIFEST: &[Feature] = &[
    extensions::FEATURE,
    launcher::FEATURE,
    files::FEATURE,
    clipboard::FEATURE,
    calendar::FEATURE,
    dictionary::FEATURE,
    calculator::FEATURE,
    apps::FEATURE,
    system::FEATURE,
    app::FEATURE,
    scripts::FEATURE,
    settings::FEATURE,
    web::FEATURE,
    aliases::FEATURE,
    snippets::FEATURE,
    snapshots::FEATURE,
    recent::FEATURE,
];

pub(super) fn permission_uses() -> impl Iterator<Item = &'static PermissionUse> {
    MANIFEST.iter().flat_map(|feature| feature.permissions)
}

pub(super) fn reload(ui: &mut Ui, config: &Config, commands: &mut ConfiguredCommands) -> bool {
    let mut refresh = extensions::register(ui, config, commands);
    for feature in MANIFEST {
        refresh |= (feature.reload)(ui, config, commands);
    }
    refresh
}

fn default_query(ui: &Ui) -> bool {
    ui.session.command_id().as_str() == apps::APPS && !ui.session.query().trim().is_empty()
}

#[cfg(test)]
#[test]
fn turning_a_ported_feature_on_turns_on_the_command_its_package_answers() {
    for bundled in MANIFEST.iter().filter_map(|feature| feature.bundled) {
        let mut config = Config {
            calculator: false,
            ..Config::default()
        };
        config.calendar.enabled = false;
        config.clipboard.enabled = false;
        turn_on_ported(bundled.package, &mut config);
        assert_eq!(
            ported_enabled(bundled.package, &config),
            Some(true),
            "{}",
            bundled.package
        );
    }
}
