//! Read macOS privacy grants without prompting, and link to the panes that change them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained, runtime::Bool};
use objc2_app_kit::NSApplication;
use objc2_contacts::{CNAuthorizationStatus, CNContactStore, CNEntityType};
use objc2_event_kit::{EKAuthorizationStatus, EKEntityType, EKEventStore};
use objc2_foundation::{NSBundle, NSError, NSOperationQueue, NSString};

use dupin_host_services::{OsAccess, OsPermission};

use crate::accessibility;

const PRIVACY_SETTINGS_URL: &str = "x-apple.systempreferences:com.apple.preference.security";
const CALENDARS_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars";
const CONTACTS_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Contacts";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    Accessibility,
    Calendars,
    Contacts,
    /// Pasting from other apps without the system's prompt: the pasteboard access policy.
    Pasteboard,
    Bluetooth,
}

/// What macOS reports for a permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Allowed,
    /// Accessibility is untrusted after Dupin previously requested access, or the pasteboard
    /// asks on every read.
    NotAllowed,
    NotDetermined,
    Denied,
    /// A configuration profile or parental controls decide, not the user.
    Restricted,
    /// Calendars: Dupin may add events but not read them.
    WriteOnly,
    Unknown,
}

impl Permission {
    /// The name System Settings lists it under.
    pub fn name(self) -> &'static str {
        match self {
            Permission::Accessibility => "Accessibility",
            Permission::Calendars => "Calendars",
            Permission::Contacts => "Contacts",
            Permission::Pasteboard => "Paste from Other Apps",
            Permission::Bluetooth => "Bluetooth",
        }
    }

    /// The row in Settings → Permissions an extension capability's OS permission joins.
    pub const fn of(permission: OsPermission) -> Self {
        match permission {
            OsPermission::Calendars => Self::Calendars,
            OsPermission::Pasteboard => Self::Pasteboard,
            OsPermission::Accessibility => Self::Accessibility,
            OsPermission::Contacts => Self::Contacts,
            OsPermission::Bluetooth => Self::Bluetooth,
        }
    }

    /// The current state, without asking for access.
    pub fn status(self) -> Access {
        match self {
            Permission::Accessibility if accessibility::is_trusted() => Access::Allowed,
            Permission::Accessibility if accessibility::was_requested() => Access::NotAllowed,
            Permission::Accessibility => Access::NotDetermined,
            Permission::Calendars => calendar_access(calendar_authorization().0),
            Permission::Contacts => contacts_access(contacts_authorization().0),
            Permission::Pasteboard => crate::clipboard::policy_access(),
            Permission::Bluetooth => crate::bluetooth::access(),
        }
    }

    /// The System Settings pane that grants this permission.
    pub fn settings_url(self) -> &'static str {
        match self {
            Permission::Accessibility => accessibility::SETTINGS_URL,
            Permission::Calendars => CALENDARS_SETTINGS_URL,
            Permission::Contacts => CONTACTS_SETTINGS_URL,
            // The per-app pasteboard list has no documented anchor.
            Permission::Pasteboard => PRIVACY_SETTINGS_URL,
            Permission::Bluetooth => crate::bluetooth::SETTINGS_URL,
        }
    }

    /// The key of `Info.plist` that says why Dupin asks, for a permission macOS asks for
    /// through a prompt of its own, which it shows only when the app has one.
    fn usage_description(self) -> Option<&'static str> {
        match self {
            Permission::Calendars => Some("NSCalendarsFullAccessUsageDescription"),
            Permission::Contacts => Some("NSContactsUsageDescription"),
            Permission::Accessibility | Permission::Pasteboard | Permission::Bluetooth => None,
        }
    }

    /// Open Privacy & Security at this permission's list.
    pub fn open_settings(self) -> bool {
        crate::workspace::open_url(self.settings_url())
    }
}

impl Access {
    /// What the extension broker is told. Anything short of allowed that only System
    /// Settings can change counts as denied, so the broker never offers a prompt for it.
    pub(crate) fn os_access(self) -> OsAccess {
        match self {
            Access::Allowed => OsAccess::Allowed,
            Access::NotDetermined => OsAccess::NotDetermined,
            Access::Restricted => OsAccess::Restricted,
            Access::NotAllowed | Access::Denied | Access::WriteOnly | Access::Unknown => OsAccess::Denied,
        }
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
    /// What the extension broker is told. A request in flight or unfinished is still
    /// undetermined; an unavailable request can't be granted from this build.
    pub fn os_access(self) -> OsAccess {
        match self {
            PermissionStatus::Access(access) => access.os_access(),
            PermissionStatus::Requesting | PermissionStatus::RequestIncomplete => OsAccess::NotDetermined,
            PermissionStatus::Unavailable => OsAccess::Restricted,
        }
    }
}

#[derive(Clone, Copy, Default)]
enum Prompt {
    #[default]
    Ready,
    Pending,
    Finished,
    Unavailable,
}

impl Prompt {
    fn status(self, access: Access) -> PermissionStatus {
        if access != Access::NotDetermined {
            return PermissionStatus::Access(access);
        }
        match self {
            Self::Ready => PermissionStatus::Access(access),
            Self::Pending => PermissionStatus::Requesting,
            Self::Finished => PermissionStatus::RequestIncomplete,
            Self::Unavailable => PermissionStatus::Unavailable,
        }
    }
}

struct PromptsInner {
    prompts: Mutex<HashMap<Permission, Prompt>>,
    changed: Box<dyn Fn(Permission) + Send + Sync>,
}

/// Coordinates the prompts macOS shows for Calendars and Contacts across the launcher and
/// Settings, so one request is in flight per permission and only a deliberate press asks again
/// after an unfinished one. The other permissions have no prompt to coordinate, so their status
/// is what macOS reports.
#[derive(Clone)]
pub struct Prompts(Arc<PromptsInner>);

impl Prompts {
    /// `changed` hears which permission's request finished.
    pub fn new(changed: impl Fn(Permission) + Send + Sync + 'static) -> Self {
        Self(Arc::new(PromptsInner {
            prompts: Mutex::default(),
            changed: Box::new(changed),
        }))
    }

    pub fn status(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Bluetooth => crate::bluetooth::status(),
            _ => self.prompt(permission).status(permission.status()),
        }
    }

    /// Request access after an explicit press in Settings or on a Request Access row.
    pub fn request(&self, permission: Permission) {
        self.start(permission, true, || permission.status(), queue_request);
    }

    /// Requests access the first time a feature that needs it is used, if macOS hasn't been
    /// asked, and otherwise only reads the status.
    pub fn request_on_use(&self, permission: Permission) -> PermissionStatus {
        self.start(permission, false, || permission.status(), queue_request)
    }

    fn prompt(&self, permission: Permission) -> Prompt {
        self.0
            .prompts
            .lock()
            .unwrap()
            .get(&permission)
            .copied()
            .unwrap_or_default()
    }

    fn start(
        &self,
        permission: Permission,
        explicit: bool,
        status: impl FnOnce() -> Access,
        request: impl FnOnce(Self, Permission) -> bool,
    ) -> PermissionStatus {
        let mut prompts = self.0.prompts.lock().unwrap();
        let prompt = prompts.entry(permission).or_default();
        let status = prompt.status(status());
        if status != PermissionStatus::Access(Access::NotDetermined)
            && !(explicit && status == PermissionStatus::RequestIncomplete)
        {
            return status;
        }
        *prompt = Prompt::Pending;
        drop(prompts);
        if request(self.clone(), permission) {
            PermissionStatus::Requesting
        } else {
            self.finish(permission, Prompt::Unavailable);
            PermissionStatus::Unavailable
        }
    }

    fn finish(&self, permission: Permission, prompt: Prompt) {
        self.0.prompts.lock().unwrap().insert(permission, prompt);
        (self.0.changed)(permission);
    }
}

/// Shows macOS's prompt for `permission` on the main thread, whose answer finishes the request;
/// false when this build can't ask, as one without the `Info.plist` key that explains why.
fn queue_request(prompts: Prompts, permission: Permission) -> bool {
    let Some(key) = permission.usage_description() else {
        return false;
    };
    if NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str(key))
        .is_none()
    {
        return false;
    }

    let request = RcBlock::new(move || {
        if permission.status() != Access::NotDetermined {
            prompts.finish(permission, Prompt::Finished);
            return;
        }
        // The launcher panel can be key while another app is active.
        let main = MainThreadMarker::new().expect("NSOperationQueue.mainQueue runs on the main thread");
        let app = NSApplication::sharedApplication(main);
        if !app.isActive() {
            app.activate();
        }
        let prompts = prompts.clone();
        let completion = RcBlock::new(move |_: Bool, _: *mut NSError| {
            prompts.finish(permission, Prompt::Finished);
        });
        thread_local! {
            static EVENTS: Retained<EKEventStore> = unsafe { EKEventStore::new() };
            static CONTACTS: Retained<CNContactStore> = unsafe { CNContactStore::new() };
        }
        // Each framework copies the completion block. Keep the stores on the main thread for
        // their lifetime.
        match permission {
            Permission::Calendars => EVENTS.with(|store| unsafe {
                store.requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&completion));
            }),
            Permission::Contacts => CONTACTS.with(|store| unsafe {
                store.requestAccessForEntityType_completionHandler(CNEntityType::Contacts, &completion);
            }),
            Permission::Accessibility | Permission::Pasteboard | Permission::Bluetooth => {
                unreachable!("only a permission with a usage description is requested")
            }
        }
    });
    // SAFETY: The copied block only captures thread-safe state.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&request) };
    true
}

pub(crate) fn calendar_authorization() -> EKAuthorizationStatus {
    // SAFETY: This status query neither requests access nor reads calendar events.
    unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) }
}

/// `EKAuthorizationStatus`; macOS 14 renamed `authorized` (3) to `fullAccess` and added
/// `writeOnly` (4).
fn calendar_access(raw: isize) -> Access {
    match raw {
        0 => Access::NotDetermined,
        1 => Access::Restricted,
        2 => Access::Denied,
        3 => Access::Allowed,
        4 => Access::WriteOnly,
        _ => Access::Unknown,
    }
}

pub(crate) fn contacts_authorization() -> CNAuthorizationStatus {
    // SAFETY: This status query neither requests access nor reads contacts.
    unsafe { CNContactStore::authorizationStatusForEntityType(CNEntityType::Contacts) }
}

/// `CNAuthorizationStatus`. Limited access (4) still reads the contacts the user chose, so it
/// counts as allowed.
fn contacts_access(raw: isize) -> Access {
    match raw {
        0 => Access::NotDetermined,
        1 => Access::Restricted,
        2 => Access::Denied,
        3 | 4 => Access::Allowed,
        _ => Access::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn calendar_requests_are_shared_and_only_an_explicit_press_retries() {
        let notifications = Arc::new(AtomicUsize::new(0));
        let access = Prompts::new({
            let notifications = notifications.clone();
            move |permission| {
                assert_eq!(permission, Permission::Calendars);
                notifications.fetch_add(1, Ordering::Relaxed);
            }
        });
        let calendars = Permission::Calendars;
        let status = Cell::new(Access::NotDetermined);
        let pending = Cell::new(None);
        let request = |access, permission| {
            assert_eq!(permission, Permission::Calendars);
            assert!(pending.replace(Some(access)).is_none());
            true
        };

        assert_eq!(
            access.start(calendars, false, || status.get(), request),
            PermissionStatus::Requesting
        );
        assert_eq!(
            access.clone().start(calendars, true, || status.get(), request),
            PermissionStatus::Requesting
        );
        pending.take().unwrap().finish(calendars, Prompt::Finished);
        assert_eq!(notifications.load(Ordering::Relaxed), 1);
        assert_eq!(
            access.start(
                calendars,
                false,
                || status.get(),
                |_, _| panic!("search retried the request")
            ),
            PermissionStatus::RequestIncomplete
        );
        assert_eq!(
            access.start(calendars, true, || status.get(), request),
            PermissionStatus::Requesting
        );
        status.set(Access::Allowed);
        pending.take().unwrap().finish(calendars, Prompt::Finished);
        assert_eq!(notifications.load(Ordering::Relaxed), 2);
        assert_eq!(
            access.start(
                calendars,
                false,
                || status.get(),
                |_, _| panic!("asked after full access")
            ),
            PermissionStatus::Access(Access::Allowed)
        );
    }

    #[test]
    fn each_permission_has_its_own_prompt() {
        let access = Prompts::new(|_| {});
        assert_eq!(
            access.start(
                Permission::Calendars,
                false,
                || Access::NotDetermined,
                |_, _| true
            ),
            PermissionStatus::Requesting
        );
        assert_eq!(
            access.start(
                Permission::Contacts,
                false,
                || Access::NotDetermined,
                |_, permission| {
                    assert_eq!(permission, Permission::Contacts);
                    true
                }
            ),
            PermissionStatus::Requesting,
            "a calendar request in flight doesn't hold back the one for contacts"
        );
        access.finish(Permission::Contacts, Prompt::Finished);
        assert_eq!(
            access.start(
                Permission::Calendars,
                true,
                || Access::NotDetermined,
                |_, _| panic!("asked again while the first was in flight")
            ),
            PermissionStatus::Requesting
        );
        assert_eq!(
            access.prompt(Permission::Contacts).status(Access::NotDetermined),
            PermissionStatus::RequestIncomplete
        );
    }

    #[test]
    fn settled_calendar_permissions_never_start_a_request() {
        let access = Prompts::new(|_| {});
        for status in [
            Access::Allowed,
            Access::Denied,
            Access::Restricted,
            Access::WriteOnly,
        ] {
            for explicit in [false, true] {
                assert_eq!(
                    access.start(
                        Permission::Calendars,
                        explicit,
                        || status,
                        |_, _| panic!("asked after macOS decided")
                    ),
                    PermissionStatus::Access(status)
                );
            }
        }
    }

    #[test]
    fn calendar_request_unavailable_does_not_leave_a_pending_prompt() {
        let access = Prompts::new(|_| {});
        assert_eq!(
            access.start(
                Permission::Calendars,
                false,
                || Access::NotDetermined,
                |_, _| false
            ),
            PermissionStatus::Unavailable
        );
        assert_eq!(
            access.start(
                Permission::Calendars,
                true,
                || Access::NotDetermined,
                |_, _| panic!("retried unavailable request")
            ),
            PermissionStatus::Unavailable
        );
    }

    #[test]
    fn calendar_statuses_map_to_access() {
        assert_eq!(calendar_access(0), Access::NotDetermined);
        assert_eq!(calendar_access(2), Access::Denied);
        assert_eq!(calendar_access(3), Access::Allowed);
        assert_eq!(calendar_access(4), Access::WriteOnly);
        assert_eq!(calendar_access(9), Access::Unknown);
    }

    #[test]
    fn contacts_statuses_map_to_access() {
        assert_eq!(contacts_access(0), Access::NotDetermined);
        assert_eq!(contacts_access(1), Access::Restricted);
        assert_eq!(contacts_access(2), Access::Denied);
        assert_eq!(contacts_access(3), Access::Allowed);
        assert_eq!(contacts_access(4), Access::Allowed);
        assert_eq!(contacts_access(9), Access::Unknown);
    }

    #[test]
    fn only_calendars_and_contacts_are_asked_for_through_a_prompt_of_their_own() {
        assert!(Permission::Calendars.usage_description().is_some());
        assert!(Permission::Contacts.usage_description().is_some());
        assert!(Permission::Accessibility.usage_description().is_none());
        assert!(Permission::Pasteboard.usage_description().is_none());
    }

    #[test]
    fn each_permission_links_to_its_privacy_pane() {
        for (permission, anchor) in [
            (Permission::Accessibility, "Privacy_Accessibility"),
            (Permission::Calendars, "?Privacy_Calendars"),
            (Permission::Contacts, "?Privacy_Contacts"),
            (Permission::Pasteboard, "com.apple.preference.security"),
            (Permission::Bluetooth, "?Privacy_Bluetooth"),
        ] {
            let url = permission.settings_url();
            assert!(url.starts_with("x-apple.systempreferences:com.apple.preference.security"));
            assert!(url.ends_with(anchor), "{url}");
        }
    }

    #[test]
    fn extension_permissions_join_their_settings_rows() {
        assert_eq!(Permission::of(OsPermission::Calendars), Permission::Calendars);
        assert_eq!(Permission::of(OsPermission::Pasteboard), Permission::Pasteboard);
        assert_eq!(Permission::of(OsPermission::Contacts), Permission::Contacts);
        assert_eq!(
            Permission::of(OsPermission::Accessibility),
            Permission::Accessibility
        );
        assert_eq!(Permission::of(OsPermission::Bluetooth), Permission::Bluetooth);
        for permission in OsPermission::ALL {
            assert_eq!(Permission::of(permission).name(), permission.name());
        }
    }

    #[test]
    fn only_allowed_access_reaches_the_broker_as_allowed() {
        for (status, expected) in [
            (PermissionStatus::Access(Access::Allowed), OsAccess::Allowed),
            (
                PermissionStatus::Access(Access::NotDetermined),
                OsAccess::NotDetermined,
            ),
            (PermissionStatus::Requesting, OsAccess::NotDetermined),
            (PermissionStatus::RequestIncomplete, OsAccess::NotDetermined),
            (PermissionStatus::Access(Access::Restricted), OsAccess::Restricted),
            (PermissionStatus::Unavailable, OsAccess::Restricted),
            (PermissionStatus::Access(Access::Denied), OsAccess::Denied),
            (PermissionStatus::Access(Access::WriteOnly), OsAccess::Denied),
            (PermissionStatus::Access(Access::NotAllowed), OsAccess::Denied),
            (PermissionStatus::Access(Access::Unknown), OsAccess::Denied),
        ] {
            assert_eq!(status.os_access(), expected, "{status:?}");
        }
    }
}
