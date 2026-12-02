use std::sync::atomic::{AtomicBool, Ordering};

use dupin_core::{Action, Item, ItemAction, Provider, ProviderError, Request, SystemCommand, View, fuzzy};

mod native;
pub use native::run;

pub type Runner = fn(SystemCommand) -> Result<(), String>;

pub const COMMANDS: [SystemCommand; 8] = [
    SystemCommand::Sleep,
    SystemCommand::LockScreen,
    SystemCommand::SleepDisplays,
    SystemCommand::Restart,
    SystemCommand::ShutDown,
    SystemCommand::LogOut,
    SystemCommand::EmptyTrash,
    SystemCommand::ToggleDarkMode,
];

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

fn symbol(command: SystemCommand) -> &'static str {
    use SystemCommand::*;
    match command {
        Sleep => "moon.fill",
        LockScreen => "lock.fill",
        SleepDisplays => "display",
        Restart => "arrow.clockwise",
        ShutDown => "power",
        LogOut => "rectangle.portrait.and.arrow.right",
        EmptyTrash => "trash",
        ToggleDarkMode => "circle.lefthalf.filled",
    }
}

pub fn needs_automation(command: SystemCommand) -> bool {
    matches!(
        command,
        SystemCommand::Restart | SystemCommand::ShutDown | SystemCommand::LogOut | SystemCommand::EmptyTrash
    )
}

pub fn execute(
    command: SystemCommand,
    automation_enabled: bool,
    runner: impl FnOnce(SystemCommand) -> Result<(), String>,
) -> Result<(), String> {
    if needs_automation(command) && !automation_enabled {
        return Err(
            "Enable System Command Automation in Dupin Settings → General to run this command.".into(),
        );
    }
    runner(command).map_err(|error| format!("{} failed. {error}", labels(command).0))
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
    fn search(&self, request: &Request, emit: &mut dyn FnMut(Vec<Item>)) -> Result<(), ProviderError> {
        let query = request.query.trim();
        if request.is_cancelled() || request.limit == 0 || query.chars().count() < 2 {
            return Ok(());
        }
        let automation_enabled = self.automation_enabled.load(Ordering::Relaxed);
        let mut items: Vec<_> = COMMANDS
            .into_iter()
            .filter(|command| automation_enabled || !needs_automation(*command))
            .filter_map(|command| {
                let (title, subtitle, prompt) = labels(command);
                let found = fuzzy::score(query, title)?;
                let mut action = ItemAction::new("run", title, Action::System(command));
                if let Some(prompt) = prompt {
                    action = action.confirm(prompt, title);
                }
                Some(Item {
                    payload: Default::default(),
                    id: title.into(),
                    view: View::Text {
                        title: title.into(),
                        subtitle: subtitle.into(),
                    },
                    record_usage: false,
                    icon: dupin_core::Icon::symbol(symbol(command)),
                    matched: found.positions,
                    completion: None,
                    score: Some(found.score),
                    primary: Some(action.id.clone()),
                    alternate: None,
                    actions: vec![action],
                })
            })
            .collect();
        items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
        items.truncate(request.limit);
        if !request.is_cancelled() && !items.is_empty() {
            emit(items);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dupin_core::Config;

    #[test]
    fn machine_sleep_precedes_display_sleep_and_short_queries_stay_quiet() {
        let provider = SystemProvider::new(false);
        for query in ["", " ", "s"] {
            provider
                .search(&Request::detached(query, COMMANDS.len()), &mut |_| {
                    panic!("unexpected system command for {query:?}");
                })
                .unwrap();
        }
        let mut results = Vec::new();
        provider
            .search(&Request::detached("sleep", COMMANDS.len()), &mut |items| {
                results.extend(items);
            })
            .unwrap();
        assert_eq!(
            results.iter().map(Item::display_title).collect::<Vec<_>>(),
            ["Sleep", "Sleep Displays"]
        );
    }

    #[test]
    fn every_command_shows_a_symbol_the_system_draws() {
        for command in COMMANDS {
            let name = symbol(command);
            assert!(dupin_core::Icon::symbol(name).is_some(), "{command:?}");
            assert!(
                crate::symbol::rgba(name, 32, 20, [0, 0, 0, 255]).is_some(),
                "{name}"
            );
        }
        let mut results = Vec::new();
        SystemProvider::new(false)
            .search(&Request::detached("lock", COMMANDS.len()), &mut |items| {
                results.extend(items);
            })
            .unwrap();
        assert_eq!(
            results[0].icon,
            Some(dupin_core::Icon::Symbol("lock.fill".into()))
        );
    }

    #[test]
    fn search_tracks_the_automation_setting() {
        let provider = SystemProvider::new(Config::default().system_automation);
        for (enabled, changed) in [(false, false), (true, true), (false, true)] {
            assert_eq!(provider.set_automation_enabled(enabled), changed);
            for command in COMMANDS {
                let mut found = false;
                provider
                    .search(
                        &Request::detached(labels(command).0, COMMANDS.len()),
                        &mut |items| {
                            found = items
                                .iter()
                                .any(|item| item.action("run") == Some(&Action::System(command)));
                        },
                    )
                    .unwrap();
                assert_eq!(found, enabled || !needs_automation(command), "{command:?}");
            }
        }
    }

    #[test]
    fn automation_is_opt_in_and_runner_failures_name_the_command() {
        assert!(!Config::default().system_automation);
        for command in [
            SystemCommand::Restart,
            SystemCommand::ShutDown,
            SystemCommand::LogOut,
            SystemCommand::EmptyTrash,
        ] {
            let error = execute(command, false, |_| panic!("Automation is disabled")).unwrap_err();
            assert!(error.contains("Dupin Settings"));
        }
        let error = execute(SystemCommand::LockScreen, false, |_| Err("Fixture error".into())).unwrap_err();
        assert_eq!(error, "Lock Screen failed. Fixture error");
    }
}
