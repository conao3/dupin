use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dupin_spawn::{Command, Stdio};

use crate::desktop_entry::{self, Locale};

#[derive(Debug)]
pub enum Action {
    Open(PathBuf),
    OpenApp {
        bundle_id: String,
        hide_if_frontmost: bool,
    },
    Reveal(PathBuf),
    OpenUrl(String),
    OpenWith {
        path: PathBuf,
        application: PathBuf,
    },
    Trash(PathBuf),
}

pub fn run(action: &Action) -> Result<(), String> {
    match action {
        Action::Open(path) => open(path)
            .then_some(())
            .ok_or_else(|| format!("Couldn't open “{}”.", path.display())),
        Action::OpenUrl(url) => xdg_open(url.as_ref())
            .then_some(())
            .ok_or_else(|| "Couldn't open this link.".into()),
        Action::Reveal(path) => {
            if !path.exists() {
                return Err(format!("“{}” no longer exists.", path.display()));
            }
            reveal(path)
                .then_some(())
                .ok_or_else(|| format!("Couldn't show “{}”.", path.display()))
        }
        Action::OpenApp { bundle_id, .. } => {
            let path = application_path(bundle_id).ok_or_else(|| format!("Couldn't find “{bundle_id}”."))?;
            run(&Action::Open(path))
        }
        Action::OpenWith { .. } => Err("Opening with another application isn't available on Linux.".into()),
        Action::Trash(_) => Err("Moving to the Trash isn't available on Linux.".into()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub path: PathBuf,
    pub name: String,
    pub default: bool,
}

pub fn applications_for(_path: &Path) -> Result<Vec<Application>, String> {
    Err("Choosing an application isn't available on Linux.".into())
}

pub fn application_path(id: &str) -> Option<PathBuf> {
    crate::apps::application_paths()
        .into_iter()
        .find_map(|(name, path)| (name == id).then_some(path))
}

pub fn application_name(id: &str) -> Option<String> {
    let text = std::fs::read_to_string(application_path(id)?).ok()?;
    let entry = desktop_entry::parse(&text, &Locale::from_env(), &desktop_entry::current_desktops())?;
    Some(entry.name)
}

pub fn open(path: &Path) -> bool {
    if path.extension().is_some_and(|e| e == "desktop") {
        launch(path)
    } else {
        xdg_open(path.as_os_str())
    }
}

fn reveal(path: &Path) -> bool {
    let folder = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    xdg_open(folder.as_os_str())
}

const HANDOFF: Duration = Duration::from_secs(2);

fn xdg_open(target: &std::ffi::OsStr) -> bool {
    let Ok(mut child) = Command::new("xdg-open")
        .arg(target)
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + HANDOFF;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                std::thread::spawn(move || child.wait());
                return true;
            }
            Err(_) => return false,
        }
    }
}

fn launch(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Some(entry) = desktop_entry::parse(&text, &Locale::from_env(), &desktop_entry::current_desktops())
    else {
        return false;
    };
    let Some(mut args) = entry
        .exec
        .as_deref()
        .and_then(|exec| desktop_entry::command(exec, &entry, path))
    else {
        return false;
    };
    if entry.terminal {
        let Some(mut terminal) = terminal() else {
            return false;
        };
        terminal.append(&mut args);
        args = terminal;
    }
    let mut command = Command::new(&args[0]);
    command
        .args(&args[1..])
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = &entry.working_dir {
        command.current_dir(dir);
    }
    command.process_group(0);
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(_) => false,
    }
}

fn terminal() -> Option<Vec<OsString>> {
    terminal_from(
        std::env::var_os("TERMINAL").filter(|t| !t.is_empty()),
        desktop_entry::find_executable,
    )
}

fn terminal_from(
    variable: Option<OsString>,
    find: impl Fn(&str) -> Option<PathBuf>,
) -> Option<Vec<OsString>> {
    if let Some(terminal) = variable {
        return Some(vec![terminal, "-e".into()]);
    }
    if let Some(path) = find("xdg-terminal-exec") {
        return Some(vec![path.into_os_string()]);
    }
    find("exo-open").map(|path| {
        vec![
            path.into_os_string(),
            "--launch".into(),
            "TerminalEmulator".into(),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_terminal_variable_then_the_launchers() {
        let none = |_: &str| None;
        let only = |name: &'static str| {
            move |program: &str| (program == name).then(|| PathBuf::from(format!("/bin/{name}")))
        };
        assert_eq!(
            terminal_from(Some("kitty".into()), only("exo-open")),
            Some(vec!["kitty".into(), "-e".into()])
        );
        assert_eq!(
            terminal_from(None, only("xdg-terminal-exec")),
            Some(vec!["/bin/xdg-terminal-exec".into()])
        );
        assert_eq!(
            terminal_from(None, only("exo-open")),
            Some(vec![
                "/bin/exo-open".into(),
                "--launch".into(),
                "TerminalEmulator".into()
            ])
        );
        assert_eq!(terminal_from(None, none), None);
    }
}
