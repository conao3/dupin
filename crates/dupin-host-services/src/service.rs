//! What the OS-backed services share: the OS access they read without prompting, and the
//! structured error a guest receives.

use std::fmt;

use dupin_broker::{OsAccess, OsPermission};
use serde::{Serialize, Serializer};

/// Why an OS-backed operation didn't run. It serializes as `{ "code": "needs-permission",
/// "permission": "calendars", "message": "…" }`, so a guest can branch on `code` and the host
/// can turn `needs-permission` into a Request Access row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceError {
    /// macOS hasn't been asked yet. Only the app asks, from a deliberate action such as Request
    /// Access, never on a guest call.
    NeedsPermission(OsPermission),
    PermissionDenied(OsPermission),
    PermissionRestricted(OsPermission),
    NeedsActivation,
    Invalid(String),
    OutOfScope(String),
    /// What the request names doesn't exist, or no longer does.
    NotFound(String),
    /// [`Authority::check`] refused the change: the caller's authority went while the service
    /// looked its target up. The caller knows why, so it reports its own failure instead.
    Withdrawn,
    Unsupported(String),
    Failed(String),
}

impl ServiceError {
    /// The error for OS access that isn't [`OsAccess::Allowed`].
    pub fn from_access(permission: OsPermission, access: OsAccess) -> Option<Self> {
        match access {
            OsAccess::Allowed => None,
            OsAccess::NotDetermined => Some(Self::NeedsPermission(permission)),
            OsAccess::Denied => Some(Self::PermissionDenied(permission)),
            OsAccess::Restricted => Some(Self::PermissionRestricted(permission)),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::NeedsPermission(_) => "needs-permission",
            Self::PermissionDenied(_) => "permission-denied",
            Self::PermissionRestricted(_) => "permission-restricted",
            Self::NeedsActivation => "needs-activation",
            Self::Invalid(_) => "invalid",
            Self::OutOfScope(_) => "out-of-scope",
            Self::NotFound(_) => "not-found",
            Self::Withdrawn => "revoked",
            Self::Unsupported(_) => "unsupported",
            Self::Failed(_) => "failed",
        }
    }

    pub fn permission(&self) -> Option<OsPermission> {
        match self {
            Self::NeedsPermission(permission)
            | Self::PermissionDenied(permission)
            | Self::PermissionRestricted(permission) => Some(*permission),
            _ => None,
        }
    }
}

/// The caller's authority over a change, which a service checks immediately before the OS call
/// that makes it. Looking the target up first (a device by its ID, an app by its process, the
/// focused window) can take long enough for the user to take the scope away, so a check made
/// only before the service runs would let the change through.
#[derive(Clone, Copy)]
pub struct Authority<'a>(&'a (dyn Fn() -> Result<(), ServiceError> + 'a));

impl<'a> Authority<'a> {
    /// `check` answers [`ServiceError::Withdrawn`] once the change may no longer be made.
    pub fn new(check: &'a (dyn Fn() -> Result<(), ServiceError> + 'a)) -> Self {
        Self(check)
    }

    pub fn check(self) -> Result<(), ServiceError> {
        (self.0)()
    }
}

impl Authority<'static> {
    /// Authority that always holds, for a change nothing can take away, such as a test's.
    pub fn granted() -> Self {
        fn granted() -> Result<(), ServiceError> {
            Ok(())
        }
        Self(&granted)
    }
}

/// The identifier a guest sees for an OS permission.
pub fn permission_id(permission: OsPermission) -> &'static str {
    match permission {
        OsPermission::Calendars => "calendars",
        OsPermission::Pasteboard => "pasteboard",
        OsPermission::Accessibility => "accessibility",
        OsPermission::Contacts => "contacts",
        OsPermission::Bluetooth => "bluetooth",
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedsPermission(permission) => write!(
                f,
                "Dupin needs {} access. Choose Request Access in Settings → Permissions.",
                permission.name()
            ),
            Self::PermissionDenied(permission) => write!(
                f,
                "macOS denied {} access for Dupin. Change it in System Settings → Privacy & Security.",
                permission.name()
            ),
            Self::PermissionRestricted(permission) => {
                write!(f, "macOS restricts {} access for Dupin.", permission.name())
            }
            Self::NeedsActivation => f.write_str("This needs you to choose the action."),
            Self::Invalid(reason) => write!(f, "The request is invalid: {reason}."),
            Self::OutOfScope(reason) => write!(f, "Not allowed: {reason}."),
            Self::NotFound(reason) => write!(f, "Not found: {reason}."),
            Self::Withdrawn => f.write_str("Dupin no longer allows this."),
            Self::Unsupported(reason) => write!(f, "Not supported: {reason}."),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for ServiceError {}

impl Serialize for ServiceError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let permission = self.permission();
        let mut state = serializer.serialize_struct("ServiceError", 2 + usize::from(permission.is_some()))?;
        state.serialize_field("code", self.code())?;
        if let Some(permission) = permission {
            state.serialize_field("permission", permission_id(permission))?;
        }
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

/// `text` cut to at most `max` bytes on a character boundary.
pub(crate) fn bounded(mut text: String, max: usize) -> String {
    text.truncate(text.floor_char_boundary(max));
    text
}

/// `text` with each run of spaces, line breaks and other control characters as one space,
/// since a title pasted from an invitation, or a name from a shared card, may carry them.
pub(crate) fn one_line(text: &str) -> String {
    text.split(|ch: char| ch.is_whitespace() || ch.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
