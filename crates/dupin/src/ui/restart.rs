use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rune::Tx;

use super::Ui;

pub struct Busy(Arc<AtomicUsize>);

impl Busy {
    pub fn new(running: Arc<AtomicUsize>) -> Self {
        running.fetch_add(1, Ordering::AcqRel);
        Self(running)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Restart {
    Update,
    Requested,
}

impl Restart {
    fn waiting_for_work(self, actions: &AtomicUsize, scripts: &AtomicUsize) -> bool {
        actions.load(Ordering::Acquire) > 0 || (self == Self::Update && scripts.load(Ordering::Acquire) > 0)
    }
}

#[test]
fn only_automatic_restart_waits_for_scripts() {
    let actions = AtomicUsize::new(0);
    let scripts = AtomicUsize::new(1);
    assert!(Restart::Update.waiting_for_work(&actions, &scripts));
    assert!(!Restart::Requested.waiting_for_work(&actions, &scripts));

    actions.store(1, Ordering::Release);
    assert!(Restart::Requested.waiting_for_work(&actions, &scripts));
}

impl Ui {
    pub fn updated(&mut self, tx: &mut Tx) {
        self.restart(Restart::Update, tx);
    }

    pub fn relaunch(&mut self, tx: &mut Tx) {
        self.restart(Restart::Requested, tx);
    }

    pub(super) fn run_app_command(&mut self, command: dupin_core::AppCommand, tx: &mut Tx) {
        use crate::update::Status;
        if command == dupin_core::AppCommand::Relaunch {
            return self.relaunch(tx);
        }
        let status = self.updater.status();
        if matches!(status, Status::Ready(_)) {
            return self.relaunch(tx);
        }
        let version = self.updater.version().to_owned();
        if !status.can_check() {
            return self.show_notice(status.outcome(&version), tx);
        }
        let updater = self.updater.clone();
        let me = self.me.clone();
        std::thread::spawn(move || {
            let outcome = match updater.check_and_wait(std::time::Duration::from_mins(10)) {
                Some(Status::Ready(_)) => return me.update(|ui, tx| ui.relaunch(tx)),
                Some(status) => status.outcome(&version),
                None => "Dupin couldn't finish checking for updates.".into(),
            };
            me.update(move |ui, tx| ui.show_notice(outcome, tx));
        });
    }

    pub fn resume_restart(&mut self, tx: &mut Tx) {
        if let Some(request) = self.relaunch.take() {
            self.restart(request, tx);
        }
    }

    fn restart(&mut self, request: Restart, tx: &mut Tx) {
        if request == Restart::Update
            && (self.me.is_visible() || self.prefs.is_visible() || self.script_output.is_visible())
        {
            self.relaunch = Some(request);
        } else if request.waiting_for_work(&self.running, self.runner.activity()) {
            self.relaunch_when_idle(request);
        } else {
            match self.updater.install_staged() {
                Ok(installed) => {
                    if installed || request == Restart::Requested {
                        if request == Restart::Requested {
                            self.stop_child_processes(tx);
                        }
                        tx.relaunch();
                    }
                }
                Err(error) => {
                    crate::log::warn(&error);
                    if request == Restart::Requested {
                        self.show_notice(error, tx);
                    }
                }
            }
        }
    }

    pub(super) fn relaunch_when_idle(&self, request: Restart) {
        let running = self.running.clone();
        let scripts = self.runner.activity().clone();
        let me = self.me.clone();
        std::thread::spawn(move || {
            while request.waiting_for_work(&running, &scripts) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            me.update(move |s, tx| s.restart(request, tx));
        });
    }
}
