use dupin_mac::privacy::Permission;
use rune::Tx;

use super::Ui;

impl Ui {
    /// macOS answered a request for `permission`, Calendars or Contacts.
    pub(crate) fn os_access_changed(&mut self, permission: Permission, tx: &mut Tx) {
        // The bundled extensions read calendars and contacts through the broker, which must
        // know first.
        crate::extensions::access::refresh_os_access(&self.extensions.bridge, &self.prompts);
        // What a package read before macOS answered, such as an empty contacts list, is read
        // again, and only a search that shows it, or Calendar's on a Calendars answer, is
        // searched again with it.
        let current = self.session.command_id().clone();
        let listed = self
            .extensions
            .forget_os_consumers_catalogues(permission, &current);
        let calendar =
            permission == Permission::Calendars && current.as_str() == crate::features::calendar::CALENDAR;
        if listed || calendar {
            let effects = self.session.refresh();
            self.apply(effects, tx);
        }
    }
}
