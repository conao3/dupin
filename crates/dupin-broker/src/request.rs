use std::path::{Component, Path};

use crate::scope::{
    AppsAccess, AudioAccess, BluetoothAccess, ClipboardAccess, ContactsAccess, ContextAccess, FilesAccess,
    Method, Origin, RemindersAccess, RowField, RowKind, Scope, ScopeKey, ScopeName, StorageOp, WindowsAccess,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Http {
        url: String,
        method: Method,
    },
    Files {
        scope: ScopeName,
        access: FilesAccess,
        path: String,
    },
    Exec {
        profile: ScopeName,
    },
    Script {
        name: ScopeName,
        output: bool,
    },
    Storage {
        op: StorageOp,
    },
    StorageSync,
    Clipboard(ClipboardAccess),
    DictionaryLookup,
    CalculatorEvaluate,
    SnippetsWrite,
    CalendarRead {
        past_days: u32,
        future_days: u32,
    },
    Windows(WindowsAccess),
    Context(ContextAccess),
    Apps(AppsAccess),
    Audio(AudioAccess),
    Contacts(ContactsAccess),
    Bluetooth(BluetoothAccess),
    RemindersRead {
        completed_days: u32,
    },
    RemindersComplete,
    Rows {
        kind: RowKind,
        field: RowField,
    },
    Query,
}

pub(crate) enum Resolved {
    Scope(ScopeKey),
    Invalid(String),
}

impl Request {
    pub(crate) fn key(&self) -> Resolved {
        Resolved::Scope(match self {
            Self::Http { url, .. } => match Origin::of_url(url) {
                Ok(origin) => ScopeKey::Http(origin),
                Err(message) => return Resolved::Invalid(message),
            },
            Self::Files { scope, path, .. } => {
                if let Err(message) = relative(path) {
                    return Resolved::Invalid(message);
                }
                ScopeKey::Files(scope.clone())
            }
            Self::Exec { profile } => ScopeKey::Exec(profile.clone()),
            Self::Script { name, .. } => ScopeKey::Script(name.clone()),
            Self::Storage { .. } => ScopeKey::Storage,
            Self::StorageSync => ScopeKey::StorageSync,
            Self::Clipboard(access) => ScopeKey::Clipboard(*access),
            Self::DictionaryLookup => ScopeKey::Dictionary,
            Self::CalculatorEvaluate => ScopeKey::Calculator,
            Self::SnippetsWrite => ScopeKey::Snippets,
            Self::CalendarRead { .. } => ScopeKey::Calendar,
            Self::Windows(access) => ScopeKey::Windows(*access),
            Self::Context(access) => ScopeKey::Context(*access),
            Self::Apps(access) => ScopeKey::Apps(*access),
            Self::Audio(access) => ScopeKey::Audio(*access),
            Self::Contacts(access) => ScopeKey::Contacts(*access),
            Self::Bluetooth(access) => ScopeKey::Bluetooth(*access),
            Self::RemindersRead { .. } => ScopeKey::Reminders(RemindersAccess::Read),
            Self::RemindersComplete => ScopeKey::Reminders(RemindersAccess::Complete),
            Self::Rows { kind, .. } => ScopeKey::Rows(*kind),
            Self::Query => ScopeKey::Query,
        })
    }

    pub(crate) fn needs_activation(&self, declared: &Scope) -> bool {
        match self {
            Self::Http { method, .. } => method.mutates(),
            Self::Exec { .. } => !matches!(declared, Scope::Exec { background: true, .. }),
            Self::Script { .. } | Self::SnippetsWrite | Self::RemindersComplete => true,
            Self::Clipboard(access) => *access != ClipboardAccess::Watch,
            Self::Windows(access) => *access == WindowsAccess::Arrange,
            Self::Apps(access) => *access == AppsAccess::Control,
            Self::Audio(access) => *access == AudioAccess::Control,
            Self::Bluetooth(access) => *access == BluetoothAccess::Connect,
            Self::Files { .. }
            | Self::Storage { .. }
            | Self::StorageSync
            | Self::DictionaryLookup
            | Self::CalculatorEvaluate
            | Self::CalendarRead { .. }
            | Self::RemindersRead { .. }
            | Self::Context(_)
            | Self::Contacts(_)
            | Self::Rows { .. }
            | Self::Query => false,
        }
    }

    pub(crate) fn exceeds(&self, declared: &Scope) -> Option<String> {
        match (self, declared) {
            (Self::Http { method, .. }, Scope::Http { methods, origin }) => (!methods.contains(method))
                .then(|| format!("{} isn't declared for {origin}", method.as_str())),
            (
                Self::Files { access, .. },
                Scope::Files {
                    access: allowed,
                    name,
                    ..
                },
            ) => (!allowed.contains(access)).then(|| {
                let access = match access {
                    FilesAccess::Read => "reading",
                    FilesAccess::List => "listing",
                };
                format!("{access} isn't declared for “{name}”")
            }),
            (
                Self::Script { output, .. },
                Scope::Script {
                    output: allowed,
                    name,
                },
            ) => (*output && !allowed).then(|| format!("returning the output of “{name}” isn't declared")),
            (
                Self::CalendarRead {
                    past_days,
                    future_days,
                },
                Scope::Calendar {
                    past_days: past,
                    future_days: future,
                },
            ) => (past_days > past || future_days > future)
                .then(|| format!("calendar reads are limited to {past} days back and {future} days ahead")),
            (
                Self::RemindersRead { completed_days },
                Scope::Reminders {
                    completed_days: declared,
                },
            ) => (completed_days > declared)
                .then(|| format!("reminders completed more than {declared} days ago aren't declared")),
            (Self::Rows { field, .. }, Scope::Rows { kind, fields }) => (!fields.contains(field))
                .then(|| format!("the {} of {} rows isn't declared", field.as_str(), kind.as_str())),
            _ => None,
        }
    }
}

fn relative(path: &str) -> Result<(), String> {
    if path.contains('\0') {
        return Err("a path can't contain NUL".into());
    }
    let path = Path::new(path);
    if path
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
    {
        Ok(())
    } else {
        Err("a path must stay inside its scope, with no `..` or leading `/`".into())
    }
}
