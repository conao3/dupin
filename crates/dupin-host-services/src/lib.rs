pub mod apps;
pub mod audio;
pub mod bluetooth;
pub mod calendar;
pub mod clipboard;
pub mod contacts;
pub mod context;
pub mod dictionary;
pub mod exec;
pub mod files;
pub mod reminders;
mod service;
pub mod windows;

pub use dupin_broker::{OsAccess, OsPermission, Trigger};
pub use service::{Authority, ServiceError, permission_id};

fn display_path(path: &std::path::Path) -> String {
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty())
        && let Ok(relative) = path.strip_prefix(&home)
    {
        return if relative.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", relative.display())
        };
    }
    path.display().to_string()
}
