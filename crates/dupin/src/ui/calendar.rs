use crate::platform::privacy::Permission;
use rune::Tx;

use super::Ui;

impl Ui {
    pub(crate) fn os_access_changed(&mut self, permission: Permission, tx: &mut Tx) {
        crate::extensions::access::refresh_os_access(&self.extensions.bridge, &self.prompts);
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
