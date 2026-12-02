use std::path::{Path, PathBuf};

pub use dupin_plugin_protocol::View;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub view: String,
    pub title: String,
    pub context: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Open(PathBuf),
    ChooseApplication(PathBuf),
    OpenWith {
        path: PathBuf,
        application: PathBuf,
    },
    Trash(PathBuf),
    Browse(PathBuf),
    Rename(PathBuf),
    ChooseDestination {
        path: PathBuf,
        transfer: Transfer,
    },
    Duplicate(PathBuf),
    Compress(PathBuf),
    System(SystemCommand),
    App(AppCommand),
    Reveal(PathBuf),
    OpenUrl(String),
    Copy(String),
    Share {
        target: ShareTarget,
        paths: Vec<PathBuf>,
    },
    CopyFiles(Vec<PathBuf>),
    RequestClipboardAccess,
    Snippet {
        text: String,
        paste: bool,
    },
    Preview(PathBuf),
    SetPinned {
        app: PathBuf,
        pinned: bool,
    },
    OpenPreferences,
    OpenSnapshots(Option<String>),
    ResumeSnapshot(String),
    Push(Page),
    Keyword(String),
    ScriptArguments(PathBuf),
    RunScript(crate::script::ScriptRun),
    ConfiguredScript {
        script: String,
        argument: String,
    },
    Extension {
        extension: String,
        request: ExtensionRequest,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtensionRequest {
    Run {
        action: String,
        data: Option<serde_json::Value>,
    },
    Paste {
        text: String,
        template: bool,
    },
    OpenHeld {
        link: String,
    },
    Allow {
        scope: String,
        revision: String,
    },
    Deny {
        scope: String,
    },
    RequestAccess {
        scope: String,
    },
    TurnOn,
    Review,
    Kind {
        action: String,
        subject: crate::kind::Subject,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Move,
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand {
    Relaunch,
    Update,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemCommand {
    Sleep,
    LockScreen,
    SleepDisplays,
    Restart,
    ShutDown,
    LogOut,
    EmptyTrash,
    ToggleDarkMode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareTarget {
    Picker,
    Service { name: String, label: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Payload {
    pub text: Option<String>,
    pub paths: Vec<PathBuf>,
}

impl Payload {
    pub fn text(value: impl Into<String>) -> Self {
        Self {
            text: Some(value.into()),
            paths: Vec::new(),
        }
    }

    pub fn nonblank_text(&self) -> Option<&str> {
        self.text.as_deref().filter(|text| !text.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.nonblank_text().is_none()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ActionDisposition {
    #[default]
    Dismiss,
    KeepOpen,
    Consume,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmation {
    pub prompt: String,
    pub button: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    Running(PathBuf),
    Pinned(PathBuf),
    Unpinned(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemAction {
    pub id: String,
    pub title: String,
    pub(crate) action: Action,
    pub(crate) disposition: ActionDisposition,
    pub(crate) confirmation: Option<Confirmation>,
    pub(crate) hidden: bool,
    condition: Option<Condition>,
}

impl ItemAction {
    pub fn new(id: &str, title: &str, action: Action) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            action,
            disposition: ActionDisposition::Dismiss,
            confirmation: None,
            hidden: false,
            condition: None,
        }
    }

    pub fn is_listed(&self) -> bool {
        !self.hidden
    }

    pub fn when(mut self, condition: Condition) -> Self {
        self.condition = Some(condition);
        self
    }

    pub fn condition(&self) -> Option<&Condition> {
        self.condition.as_ref()
    }

    pub fn keep_open(mut self) -> Self {
        self.disposition = ActionDisposition::KeepOpen;
        self
    }

    pub fn confirm(mut self, prompt: &str, button: &str) -> Self {
        self.confirmation = Some(Confirmation {
            prompt: prompt.into(),
            button: button.into(),
        });
        self
    }

    pub fn confirmation(&self) -> Option<&Confirmation> {
        self.confirmation.as_ref()
    }

    pub fn consumes(mut self) -> Self {
        self.disposition = ActionDisposition::Consume;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Accessory {
    Text(String),
    Tag(String),
    Freshness(u64),
    State(RowState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Offline,
    Stale,
}

impl RowState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Stale => "Stale",
        }
    }
}

pub fn ago_ms(now: u64, then: u64) -> String {
    let seconds = now.saturating_sub(then) / 1000;
    match seconds {
        0..60 => format!("{seconds} s ago"),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86_400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    File(PathBuf),
    Image(PathBuf),
    Host(HostImage),
    Symbol(String),
}

pub use dupin_plugin_protocol::symbol::{MAX_SYMBOL_NAME, SYMBOL_PREFIX, is_symbol_name};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HostImage {
    pub extension: String,
    pub source: HostImageSource,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HostImageSource {
    Blob(String),
    File { path: PathBuf, handle: String },
}

impl HostImage {
    pub(crate) fn text_bytes(&self) -> usize {
        self.extension.len()
            + match &self.source {
                HostImageSource::Blob(handle) => handle.len(),
                HostImageSource::File { path, handle } => path.as_os_str().len() + handle.len(),
            }
    }
}

impl Icon {
    pub fn declared(path: PathBuf) -> Self {
        const IMAGES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "svg", "pdf", "icns", "tiff"];
        let image = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| IMAGES.contains(&extension.to_ascii_lowercase().as_str()));
        if image {
            Self::Image(path)
        } else {
            Self::File(path)
        }
    }

    pub fn symbol(name: &str) -> Option<Self> {
        is_symbol_name(name).then(|| Self::Symbol(name.to_owned()))
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::File(path) | Self::Image(path) => Some(path),
            Self::Host(_) | Self::Symbol(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub view: View,
    pub payload: Payload,
    pub record_usage: bool,
    pub icon: Option<Icon>,
    pub matched: Vec<usize>,
    pub completion: Option<String>,
    pub score: Option<i32>,
    pub primary: Option<String>,
    pub alternate: Option<String>,
    pub actions: Vec<ItemAction>,
}

impl Item {
    pub fn path(path: PathBuf, title: String, matched: Vec<usize>) -> Self {
        let opening = crate::kind::opening(&path);
        Self::path_with(path, title, matched, opening)
    }

    pub(crate) fn path_with(
        path: PathBuf,
        title: String,
        matched: Vec<usize>,
        resolved: crate::kind::Resolved,
    ) -> Self {
        let subtitle = path
            .parent()
            .map(|p| tilde(&p.to_string_lossy()))
            .unwrap_or_default();
        Item {
            id: path.to_string_lossy().into_owned(),
            view: View::Text { title, subtitle },
            payload: Payload {
                text: None,
                paths: vec![path.clone()],
            },
            record_usage: true,
            icon: Some(Icon::File(path.clone())),
            matched,
            completion: None,
            score: None,
            primary: resolved.primary,
            alternate: resolved.alternate,
            actions: resolved.actions,
        }
    }

    pub fn has_actions(&self) -> bool {
        self.actions.iter().any(ItemAction::is_listed) || !self.payload.is_empty()
    }

    pub fn display_title(&self) -> &str {
        match &self.view {
            View::Text { title, .. } | View::Detail { title, .. } => title,
            View::Pair { source, .. } => source,
        }
    }

    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions
            .iter()
            .find(|action| action.id == id)
            .map(|action| &action.action)
    }

    pub fn item_action(&self, id: &str) -> Option<&ItemAction> {
        self.actions.iter().find(|action| action.id == id)
    }
}

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

pub fn tilde(path: &str) -> String {
    match home().as_deref().and_then(Path::to_str) {
        Some(home) if path.starts_with(home) => {
            let rest = &path[home.len()..];
            if rest.is_empty() || rest.starts_with('/') {
                format!("~{rest}")
            } else {
                path.to_owned()
            }
        }
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freshness_is_written_to_the_second_within_a_minute() {
        let at = 1_700_000_000_000;
        for (later, written) in [
            (0, "0 s ago"),
            (999, "0 s ago"),
            (12_345, "12 s ago"),
            (59_999, "59 s ago"),
            (60_000, "1 min ago"),
            (7_200_000, "2 h ago"),
            (3 * 86_400_000, "3 d ago"),
        ] {
            assert_eq!(ago_ms(at + later, at), written, "{later}");
        }
        assert_eq!(
            ago_ms(at, at + 5_000),
            "0 s ago",
            "a time ahead of the clock reads as now"
        );
    }

    #[test]
    fn symbol_names_are_ascii_words_joined_by_dots() {
        for name in ["moon.fill", "lock", "circle.lefthalf.filled", "1.circle", "a"] {
            assert_eq!(Icon::symbol(name), Some(Icon::Symbol(name.into())), "{name}");
        }
        let long = "a".repeat(MAX_SYMBOL_NAME + 1);
        for name in [
            "",
            ".moon",
            "moon.",
            "moon..fill",
            "moon fill",
            "moon/fill",
            "../moon",
            "moon-fill",
            "moon_fill",
            "\u{ff4d}oon",
            long.as_str(),
        ] {
            assert_eq!(Icon::symbol(name), None, "{name:?}");
        }
        assert!(Icon::symbol(&"a".repeat(MAX_SYMBOL_NAME)).is_some());
        assert_eq!(Icon::Symbol("moon".into()).path(), None);
    }
}
