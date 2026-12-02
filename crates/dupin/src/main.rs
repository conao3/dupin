macro_rules! launcher_wide {
    ($type:ty, $init:expr) => {{
        #[cfg(not(test))]
        {
            static VALUE: std::sync::OnceLock<$type> = std::sync::OnceLock::new();
            VALUE.get_or_init(|| $init)
        }
        #[cfg(test)]
        {
            thread_local! {
                static VALUE: &'static $type = Box::leak(Box::new($init));
            }
            VALUE.with(|value| *value)
        }
    }};
}

const VERSION: &str = include_str!("../../../VERSION").trim_ascii();

mod app;
mod backdrop;
mod calculator;
mod catalog_watch;
mod cli;
mod clipboard;
mod commands;
mod composition;
mod control;
mod extension_install;
mod extensions;
mod features;
mod hotkey;
mod http;
mod latency;
mod list_keys;
mod log;
mod mcp;
mod notices;
mod out;
mod prefs;
mod receivers;
mod recording;
mod scripts;
mod settings;
mod shader;
mod snapshots;
mod snippets;
mod store;
mod stored;
mod symbols;
mod sync;
mod sync_cli;
mod synced;
mod telemetry;
mod trace;
mod ui;
mod update;
mod view;
mod wall_clock;
mod watch_source;
mod web;

#[cfg(target_os = "linux")]
use dupin_linux as platform;
#[cfg(target_os = "macos")]
use dupin_mac as platform;

use dupin_settings::icons;

fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == dupin_extension_host::FLAG)
    {
        dupin_extension_host::serve();
    }
    if cli::run() {
        return;
    }
    app::run();
}
