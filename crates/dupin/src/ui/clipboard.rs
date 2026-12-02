use std::path::PathBuf;

use dupin_extension_bridge::{ClipboardAccess, OsAccess, OsPermission, Request, Trigger};
use rune::Tx;

use super::snippets::RowText;
use super::{Busy, PendingPaste, Ui};
use crate::extensions::Extension;

const PASTE_ACCESS_NOTICE: &str = "Copied. To paste into the front app as well, allow Dupin in System Settings › Privacy & Security › Accessibility.";

impl Ui {
    pub(super) fn copy_files(&mut self, paths: &[PathBuf]) {
        if rune::tooling::is_headless() {
            return;
        }
        let copied = match paths.iter().find(|path| path.symlink_metadata().is_err()) {
            Some(gone) => Err(format!("“{}” no longer exists.", gone.display())),
            None => crate::platform::clipboard::copy_files(paths),
        };
        if let Err(error) = copied {
            self.notice_after_close = Some(error);
        }
    }

    pub(crate) fn apply_clipboard(&mut self, config: &dupin_core::config::Clipboard) -> bool {
        let toggled = self.clipboard.apply(config, &self.extensions.bridge);
        if toggled {
            self.install_declarations();
        }
        toggled
    }

    pub(super) fn paste_clipboard(&self, permit: &dupin_extension_bridge::Permit) {
        if !self.extensions.bridge.validate(permit) {
            return;
        }
        let me = self.me.clone();
        let busy = Busy::new(self.running.clone());
        let key = crate::platform::paste::key_code();
        std::thread::spawn(move || {
            if let Err(error) = crate::platform::paste::press(key) {
                me.update(move |ui, tx| ui.show_notice(error, tx));
            }
            drop(busy);
        });
    }

    pub(super) fn close_after_copy(&mut self, extension: &Extension, paste: bool, tx: &mut Tx) {
        if paste {
            let request = Request::Clipboard(ClipboardAccess::Paste);
            match self
                .extensions
                .bridge
                .authorize(&extension.package, &request, Trigger::Activation)
            {
                Ok(permit) if !rune::tooling::is_headless() && self.may_paste(PASTE_ACCESS_NOTICE) => {
                    self.paste_after_close = Some(PendingPaste::Clipboard { permit });
                }
                Ok(_) => {}
                Err(refused) => self.notice_after_close = Some(format!("Copied instead. {refused}")),
            }
        }
        self.hide_and_reset(tx);
    }

    pub(super) fn run_paste(&mut self, extension: &Extension, text: String, template: bool, tx: &mut Tx) {
        let text = RowText::new(text, template);
        if let Some(notice) = crate::features::paste_notice(&extension.package) {
            if rune::tooling::is_headless() || !self.may_paste(notice) {
                return self.hand_over(text, false, tx);
            }
            self.extensions
                .bridge
                .set_os_access(OsPermission::Accessibility, OsAccess::Allowed);
        }
        let paste = Request::Clipboard(ClipboardAccess::Paste);
        match self
            .extensions
            .bridge
            .authorize(&extension.package, &paste, Trigger::Activation)
        {
            Ok(permit) if !rune::tooling::is_headless() && self.may_paste(PASTE_ACCESS_NOTICE) => {
                self.paste_after_close = Some(PendingPaste::Extension { text, permit });
            }
            Ok(_) => self.hand_over(text, false, tx),
            Err(refused) => {
                self.hand_over(text, false, tx);
                self.notice_after_close = Some(format!("Copied instead. {refused}"));
            }
        }
    }

    pub(super) fn request_clipboard_access(&self) {
        let busy = Busy::new(self.running.clone());
        std::thread::spawn(move || {
            crate::platform::clipboard::request_access();
            drop(busy);
        });
    }
}
