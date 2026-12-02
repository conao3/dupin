use dupin_host_services::{OsAccess, OsPermission};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Accessibility,
    Calendars,
    Reminders,
    Contacts,
    Pasteboard,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Allowed,
    NotAllowed,
    NotDetermined,
    Denied,
    Restricted,
    WriteOnly,
    Unknown,
}

impl Permission {
    pub fn name(self) -> &'static str {
        match self {
            Self::Accessibility => "Accessibility",
            Self::Calendars => "Calendars",
            Self::Reminders => "Reminders",
            Self::Contacts => "Contacts",
            Self::Pasteboard => "Pasteboard",
            Self::Bluetooth => "Bluetooth",
        }
    }

    pub const fn of(permission: OsPermission) -> Self {
        match permission {
            OsPermission::Accessibility => Self::Accessibility,
            OsPermission::Calendars => Self::Calendars,
            OsPermission::Reminders => Self::Reminders,
            OsPermission::Contacts => Self::Contacts,
            OsPermission::Pasteboard => Self::Pasteboard,
            OsPermission::Bluetooth => Self::Bluetooth,
        }
    }

    pub fn status(self) -> Access {
        Access::Restricted
    }

    pub fn settings_url(self) -> &'static str {
        ""
    }

    pub fn open_settings(self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionStatus {
    Access(Access),
    Requesting,
    RequestIncomplete,
    Unavailable,
}

impl PermissionStatus {
    pub fn os_access(self) -> OsAccess {
        match self {
            Self::Access(Access::Allowed) => OsAccess::Allowed,
            Self::Access(Access::NotDetermined) | Self::Requesting | Self::RequestIncomplete => {
                OsAccess::NotDetermined
            }
            Self::Access(Access::Restricted) | Self::Unavailable => OsAccess::Restricted,
            Self::Access(_) => OsAccess::Denied,
        }
    }
}

#[derive(Clone)]
pub struct Prompts(());

impl Prompts {
    pub fn new(_changed: impl Fn(Permission) + Send + Sync + 'static) -> Self {
        Self(())
    }

    pub fn status(&self, _permission: Permission) -> PermissionStatus {
        PermissionStatus::Unavailable
    }

    pub fn request(&self, _permission: Permission) {}

    pub fn request_on_use(&self, permission: Permission) -> PermissionStatus {
        self.status(permission)
    }
}
