use crate::platform::{accessibility, quick_look::Previewer, window::DisplayNotice};
use dupin_core::InputSource;
use rune::Tx;
#[cfg(target_os = "macos")]
use rune::raw_window_handle::RawWindowHandle;

use super::{PendingPaste, Ui, selection::SelectionRequest};

#[cfg(target_os = "linux")]
const FOCUS_SETTLE: f64 = 0.15;

impl Ui {
    pub(super) fn on_screen(&self) -> bool {
        self.shown || rune::tooling::is_headless()
    }

    pub(super) fn toggle(&mut self, tx: &mut Tx) {
        if self.picker.is_some() {
            self.finish_pick(None, tx);
            return;
        }
        let visible = self.me.is_visible();
        crate::trace::panel("toggle", visible, self.shown);
        if visible && !self.closing() {
            self.dismiss(tx);
        } else {
            self.show(tx);
        }
    }

    pub(super) fn show(&mut self, tx: &mut Tx) {
        if self.closing() {
            self.show_after_close = true;
            return;
        }
        self.show_now(tx);
    }

    fn closing(&self) -> bool {
        !self.shown && self.me.is_visible()
    }

    fn show_now(&mut self, tx: &mut Tx) {
        self.show_after_close = false;
        if self.selection_request == SelectionRequest::Reading {
            self.selection_request = SelectionRequest::Superseded;
        }
        crate::trace::summoned();
        #[cfg(target_os = "linux")]
        if !self.shown && !rune::tooling::is_headless() {
            self.focus_lost_until = None;
            let deadline = tx.clock() + FOCUS_SETTLE;
            self.focus_wanted_until = Some(deadline);
            tx.wake_at(deadline);
        }
        if !self.shown && !rune::tooling::is_headless() {
            self.front.capture();
            crate::extensions::access::refresh_os_access(&self.extensions.bridge, &self.prompts);
        }
        if let Some(problem) = self.backdrop.refresh() {
            crate::log::warn(problem);
        }
        self.query.focused = true;
        if !self.shown {
            self.place_panel(tx);
            if self.notice().is_none()
                && let Some(notice) =
                    crate::telemetry::get().and_then(crate::telemetry::Telemetry::take_notice)
            {
                self.notices.persistent(notice.to_owned(), None);
            }
        }
        self.shown = true;
        self.shown_at = tx.clock();
        self.force_input_source();
        self.me.show();
        if self.session.query().is_empty() {
            self.refresh_default(tx);
        }
    }

    pub fn open_accessibility_settings(&mut self, tx: &mut Tx) {
        if rune::tooling::is_headless()
            || (!self.selection_permission_required
                && self.display_notice != Some(DisplayNotice::AccessibilityRequired))
        {
            return;
        }
        self.accessibility_after_close = true;
        self.dismiss(tx);
    }

    fn force_input_source(&mut self) {
        use crate::platform::input_source::{Target, select};
        if self.restore_input.is_some() {
            return;
        }
        let target = match &self.input_source {
            InputSource::Keep => return,
            InputSource::Ascii => Target::Ascii,
            InputSource::Id(id) => Target::Id(id.clone()),
        };
        self.restore_input = select(&target);
    }

    pub fn dismiss(&mut self, tx: &mut Tx) {
        if self.picker.is_some() {
            self.finish_pick(None, tx);
            return;
        }
        if !self.shown {
            return;
        }
        self.hide_and_reset(tx);
    }

    pub(super) fn hide_and_reset(&mut self, tx: &mut Tx) {
        let effects = self.session.reset();
        self.hide(tx);
        self.apply(effects, tx);
    }

    pub(super) fn prepare_settings(&mut self) {
        crate::trace::settings("requested");
        self.settings_after_close = true;
    }

    pub fn reopened(&mut self, _: bool, tx: &mut Tx) -> bool {
        if self.shown {
            self.prepare_settings();
            self.dismiss(tx);
        } else {
            crate::trace::settings("reopened");
            self.prefs.update(|prefs, _| prefs.open_settings());
        }
        true
    }

    pub fn closed(&mut self, tx: &mut Tx) {
        crate::trace::panel("closed", self.me.is_visible(), self.shown);
        let show_snapshots = std::mem::take(&mut self.snapshots_after_close);
        let show_settings = std::mem::take(&mut self.settings_after_close);
        if std::mem::take(&mut self.accessibility_after_close) {
            let me = self.me.clone();
            std::thread::spawn(move || {
                if !accessibility::is_trusted() && accessibility::request_once() {
                    return;
                }
                let settings =
                    crate::platform::workspace::Action::OpenUrl(accessibility::SETTINGS_URL.into());
                if let Err(error) = crate::platform::workspace::run(&settings) {
                    me.update(move |ui, tx| ui.show_notice(error, tx));
                }
            });
        }
        match self.paste_after_close.take() {
            Some(PendingPaste::Snippet(snippet)) => self.deliver_snippet(snippet, true, tx),

            Some(PendingPaste::Clipboard { permit }) => self.paste_clipboard(&permit),
            Some(PendingPaste::Extension { text, permit }) => {
                let paste = self.extensions.bridge.validate(&permit);
                self.hand_over(text, paste, tx);
            }
            None => {}
        }
        if let Some(notice) = self.notice_after_close.take() {
            self.show_notice(notice, tx);
        }
        if let Some(id) = self.script_output_after_close.take() {
            self.show_script_output(id);
        }
        if show_snapshots {
            self.prefs.update(|prefs, _| prefs.open_snapshots());
        }
        if show_settings {
            crate::trace::settings("panel closed");
            self.prefs.update(|prefs, _| prefs.open_settings());
        }
        if self.show_after_close {
            self.me.update(Self::show_now);
        } else if !show_snapshots && !show_settings && self.relaunch.is_some() {
            self.me.update(Self::resume_restart);
        }
    }

    pub(super) fn hide(&mut self, tx: &mut Tx) {
        self.script_entry = None;
        self.script_card = None;
        crate::trace::panel("hide", self.me.is_visible(), self.shown);
        self.action_screen = None;
        self.sharing.close();
        if let Some(preview) = self.quick_look.borrow().as_ref() {
            preview.close();
        }
        if let Some(previous) = self.restore_input.take() {
            previous.restore();
        }
        self.query.clear();
        self.shown = false;
        self.notices.clear();
        self.selection_permission_required = false;
        tx.close_window();
        if !self.settings_after_close
            && !self.snapshots_after_close
            && self.script_output_after_close.is_none()
            && let Some(request) = self.relaunch.take()
        {
            self.relaunch_when_idle(request);
        }
    }

    pub fn stop_child_processes(&mut self, _: &mut Tx) {
        self.runner.kill_all_now();
    }

    pub(super) fn quit(&mut self, tx: &mut Tx) {
        self.updater.install_on_quit();
        tx.quit();
    }

    pub fn set_panel_window(&mut self, window: rune::WindowHandle) {
        self.panel_window = Some(window);
    }

    #[cfg(target_os = "macos")]
    pub fn focus_changed(&mut self, focused: bool, tx: &mut Tx) {
        if !focused {
            self.dismiss_if_unfocused(tx);
        }
    }

    #[cfg(target_os = "linux")]
    pub fn focus_changed(&mut self, focused: bool, tx: &mut Tx) {
        if !self.shown {
            return;
        }
        if focused {
            self.focus_wanted_until = None;
            self.focus_lost_until = None;
        } else if self.focus_wanted_until.is_none() {
            let deadline = tx.clock() + FOCUS_SETTLE;
            self.focus_lost_until = Some(deadline);
            tx.wake_at(deadline);
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn poll_focus(&mut self, clock: f64, tx: &mut Tx) {
        if !self.shown {
            return;
        }
        if let Some(deadline) = self.focus_wanted_until {
            if clock >= deadline {
                self.focus_wanted_until = None;
                self.me.focus();
            } else {
                tx.wake_at(deadline);
            }
        }
        if let Some(deadline) = self.focus_lost_until {
            if clock >= deadline {
                self.focus_lost_until = None;
                self.dismiss_if_unfocused(tx);
            } else {
                tx.wake_at(deadline);
            }
        }
    }

    pub(super) fn dismiss_if_unfocused(&mut self, tx: &mut Tx) {
        let auxiliary_owns_focus = self.sharing.is_active()
            || self
                .quick_look
                .borrow()
                .as_ref()
                .is_some_and(Previewer::panel_is_key);
        if self.shown && !auxiliary_owns_focus && !self.panel_is_key() {
            self.dismiss(tx);
        }
    }

    #[cfg(target_os = "macos")]
    fn panel_is_key(&self) -> bool {
        self.panel_window.as_ref().is_some_and(|window| {
            window
                .with_raw_handle(|handle| match handle.as_raw() {
                    // SAFETY: Rune lends this live view only for this main-thread callback.
                    RawWindowHandle::AppKit(appkit) => unsafe {
                        crate::platform::window::is_key_window(appkit.ns_view)
                    },
                    _ => false,
                })
                .unwrap_or(false)
        })
    }

    #[cfg(target_os = "linux")]
    fn panel_is_key(&self) -> bool {
        false
    }

    #[cfg(target_os = "macos")]
    pub fn preview_panel_resigned(&mut self, tx: &mut Tx) {
        if !self.shown {
            return;
        }
        let keep = self
            .quick_look
            .borrow()
            .as_ref()
            .is_some_and(|preview| preview.finish_focus_transfer());
        if !keep {
            self.dismiss_if_unfocused(tx);
        }
    }
}
