#![cfg(target_os = "linux")]

pub mod accessibility;
pub mod apps;
pub mod bundle;
pub mod clipboard;
pub mod clock;
mod desktop_entry;
pub mod dirs;
pub mod file_ops;
mod folder;
pub mod font;
pub mod input_source;
pub mod keychain;
pub mod kinds;
pub mod login_item;
pub mod machine;
pub mod paste;
pub mod pick;
pub mod privacy;
mod providers;
pub mod quick_look;
mod recent;
pub mod running_apps;
pub mod secret_prompt;
pub mod selection;
pub mod sharing;
pub mod symbol;
pub mod system_commands;
pub mod system_hotkey;
pub mod thumbnail;
pub mod watcher;
pub mod window;
pub mod window_management;
pub mod workspace;

pub use apps::{AppsProvider, AppsWatcher};
pub use folder::{FolderProvider, browsable};
pub use providers::{SNAPSHOTS_SYMBOL, SettingsProvider, SpotlightProvider, Target};
pub use recent::RecentProvider;
pub use watcher::PathWatcher;

pub const FIXTURE_CLOCK: i64 = 1_795_420_800_000;
