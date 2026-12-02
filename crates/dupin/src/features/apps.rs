use std::path::PathBuf;

use dupin_core::{CommandError, CommandSpec, Config};

use super::{Feature, Source};
use crate::commands::{Configure, Providers, id, presentation};

pub(crate) const APPS: &str = "apps.search";
pub(crate) const SOURCE: &str = "apps";

pub(crate) const HEADLESS_APPS: &str = "DUPIN_HEADLESS_APPS";

pub(crate) fn headless_roots() -> Option<Vec<PathBuf>> {
    if !rune::tooling::is_headless() && !crate::recording::active() {
        return None;
    }
    let list = std::env::var_os(HEADLESS_APPS)?;
    Some(
        std::env::split_paths(&list)
            .filter(|root| !root.as_os_str().is_empty())
            .collect(),
    )
}

pub(crate) const HEADLESS_RUNNING: &str = "DUPIN_HEADLESS_RUNNING";

pub(crate) fn running() -> std::collections::HashSet<PathBuf> {
    if !rune::tooling::is_headless() && !crate::recording::active() {
        return crate::platform::running_apps::paths();
    }
    std::env::var_os(HEADLESS_RUNNING)
        .map(|list| {
            std::env::split_paths(&list)
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub(super) const FEATURE: Feature = Feature {
    configure,
    start,
    sources: &[Source {
        name: SOURCE,
        command: APPS,
        matcher: Some(dupin_core::filter::FUZZY),
        rows: Some(dupin_broker::RowKind::App),
    }],
    ..Feature::EMPTY
};

fn configure(_: &Config, commands: &mut Configure) -> Result<(), CommandError> {
    let command = id(APPS);
    commands.registry.register(CommandSpec::new(
        command.clone(),
        50,
        presentation("Search apps", None, None, Some("No matches"), false, 0.0),
    ))?;
    commands.defaults.push(command);
    Ok(())
}

fn start(providers: &mut Providers) {
    providers.add_source(SOURCE, providers.apps.clone());
}
