use std::sync::atomic::{AtomicBool, Ordering};

use dupin_core::{Item, Provider, ProviderError, Request, SystemCommand};

pub type Runner = fn(SystemCommand) -> Result<(), String>;

pub const COMMANDS: [SystemCommand; 0] = [];

pub fn labels(command: SystemCommand) -> (&'static str, &'static str, Option<&'static str>) {
    use SystemCommand::*;
    match command {
        Sleep => ("Sleep", "Put this Mac to sleep", None),
        LockScreen => ("Lock Screen", "Lock this session", None),
        SleepDisplays => (
            "Sleep Displays",
            "Turn off displays while the Mac stays awake",
            None,
        ),
        Restart => ("Restart", "Restart this Mac", Some("Restart this Mac?")),
        ShutDown => ("Shut Down", "Turn off this Mac", Some("Shut down this Mac?")),
        LogOut => (
            "Log Out",
            "End this login session",
            Some("Log out of this account?"),
        ),
        EmptyTrash => (
            "Empty Trash",
            "Permanently delete items in the Trash",
            Some("Permanently delete all items in the Trash?"),
        ),
        ToggleDarkMode => ("Toggle Dark Mode", "Switch the macOS appearance", None),
    }
}

pub fn needs_automation(command: SystemCommand) -> bool {
    matches!(
        command,
        SystemCommand::Restart | SystemCommand::ShutDown | SystemCommand::LogOut | SystemCommand::EmptyTrash
    )
}

pub fn run(_command: SystemCommand) -> Result<(), String> {
    Err("System commands aren't supported on Linux yet.".into())
}

pub fn execute(
    command: SystemCommand,
    _automation_enabled: bool,
    runner: impl FnOnce(SystemCommand) -> Result<(), String>,
) -> Result<(), String> {
    runner(command)
}

pub struct SystemProvider {
    automation_enabled: AtomicBool,
}

impl SystemProvider {
    pub fn new(automation_enabled: bool) -> Self {
        Self {
            automation_enabled: AtomicBool::new(automation_enabled),
        }
    }

    pub fn set_automation_enabled(&self, enabled: bool) -> bool {
        self.automation_enabled.swap(enabled, Ordering::Relaxed) != enabled
    }
}

impl Provider for SystemProvider {
    fn search(&self, _: &Request, _: &mut dyn FnMut(Vec<Item>)) -> Result<(), ProviderError> {
        Ok(())
    }
}
