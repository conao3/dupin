use std::path::PathBuf;

use dupin_core::item::Transfer;
use rune::Tx;

use super::Ui;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum FileAction {
    Rename,
    Transfer(Transfer),
    Duplicate,
    Compress,
    Trash,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct FileOperation {
    pub(super) action: FileAction,
    pub(super) path: PathBuf,
}

#[derive(PartialEq, Eq)]
pub(super) enum NoticeOwner {
    File(FileOperation),
    Extension(String),
}

enum Lifetime {
    Persistent(Option<NoticeOwner>),
    Timed(f64),
}

struct Notice {
    message: String,
    lifetime: Lifetime,
}

#[derive(Default)]
pub(super) struct Notices(Option<Notice>);

impl Notices {
    pub(super) fn message(&self) -> Option<&str> {
        self.0.as_ref().map(|notice| notice.message.as_str())
    }

    pub(super) fn clear(&mut self) {
        self.0 = None;
    }

    pub(super) fn persistent(&mut self, message: String, owner: Option<NoticeOwner>) {
        self.0 = Some(Notice {
            message,
            lifetime: Lifetime::Persistent(owner),
        });
    }

    pub(super) fn timed(&mut self, message: String, owner: Option<&NoticeOwner>, until: f64) -> bool {
        if let Some(Notice {
            lifetime: Lifetime::Persistent(current),
            ..
        }) = &self.0
            && (owner.is_none() || owner != current.as_ref())
        {
            return false;
        }
        self.0 = Some(Notice {
            message,
            lifetime: Lifetime::Timed(until),
        });
        true
    }

    pub(super) fn expire(&mut self, clock: f64) -> bool {
        if matches!(&self.0, Some(Notice { lifetime: Lifetime::Timed(until), .. }) if clock >= *until) {
            self.clear();
            return true;
        }
        false
    }
}

impl Ui {
    pub fn show_notice(&mut self, message: String, tx: &mut Tx) {
        self.show_persistent_notice(message, None, tx);
    }

    pub(super) fn show_persistent_notice(
        &mut self,
        message: String,
        owner: Option<FileOperation>,
        tx: &mut Tx,
    ) {
        self.notices.persistent(message, owner.map(NoticeOwner::File));
        tx.instant();
        self.show(tx);
    }

    pub fn notice(&self) -> Option<&str> {
        self.notices.message()
    }

    pub(super) fn timed_notice(&mut self, notice: String, tx: &mut Tx) {
        self.show_timed_notice(notice, None, tx);
    }

    pub(super) fn show_timed_notice(&mut self, message: String, owner: Option<&FileOperation>, tx: &mut Tx) {
        let until = tx.clock() + 5.0;
        let owner = owner.cloned().map(NoticeOwner::File);
        if self.notices.timed(message, owner.as_ref(), until) {
            tx.wake_at(until);
        }
    }

    pub(super) fn show_extension_failure(&mut self, message: String, extension: &str, tx: &mut Tx) {
        self.notices
            .persistent(message, Some(NoticeOwner::Extension(extension.to_owned())));
        tx.instant();
        self.show(tx);
    }

    pub(super) fn show_extension_timed_notice(&mut self, message: String, extension: &str, tx: &mut Tx) {
        let until = tx.clock() + 5.0;
        let owner = NoticeOwner::Extension(extension.to_owned());
        if self.notices.timed(message, Some(&owner), until) {
            tx.wake_at(until);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successful_retry_replaces_its_failure_with_an_expiring_notice() {
        let mut notices = Notices::default();
        let operation = || FileOperation {
            action: FileAction::Duplicate,
            path: "report.txt".into(),
        };
        notices.persistent("Couldn't duplicate".into(), Some(NoticeOwner::File(operation())));

        assert!(notices.timed("Duplicated".into(), Some(&NoticeOwner::File(operation())), 5.0));
        assert_eq!(notices.message(), Some("Duplicated"));
        assert!(notices.expire(5.0));
        assert_eq!(notices.message(), None);

        notices.persistent(
            "Image action needs access".into(),
            Some(NoticeOwner::Extension("image-output".into())),
        );
        assert!(notices.timed(
            "Copied SVG".into(),
            Some(&NoticeOwner::Extension("image-output".into())),
            10.0
        ));
        assert_eq!(notices.message(), Some("Copied SVG"));
    }

    #[test]
    fn successes_leave_unrelated_persistent_notices_visible() {
        let mut notices = Notices::default();
        let operation = FileOperation {
            action: FileAction::Duplicate,
            path: "report.txt".into(),
        };
        notices.persistent("Couldn't register hotkey".into(), None);
        assert!(!notices.timed(
            "Duplicated".into(),
            Some(&NoticeOwner::File(operation.clone())),
            5.0
        ));
        assert_eq!(notices.message(), Some("Couldn't register hotkey"));

        notices.persistent(
            "Couldn't duplicate another file".into(),
            Some(NoticeOwner::File(FileOperation {
                action: FileAction::Duplicate,
                path: "other.txt".into(),
            })),
        );
        assert!(!notices.timed(
            "Duplicated".into(),
            Some(&NoticeOwner::File(operation.clone())),
            5.0
        ));
        assert_eq!(notices.message(), Some("Couldn't duplicate another file"));

        notices.persistent(
            "Couldn't compress".into(),
            Some(NoticeOwner::File(FileOperation {
                action: FileAction::Compress,
                path: "report.txt".into(),
            })),
        );
        assert!(!notices.timed("Duplicated".into(), Some(&NoticeOwner::File(operation)), 5.0));
        assert!(!notices.timed("Snapshot saved".into(), None, 5.0));
        assert_eq!(notices.message(), Some("Couldn't compress"));

        notices.persistent(
            "Another extension failed".into(),
            Some(NoticeOwner::Extension("other".into())),
        );
        assert!(!notices.timed(
            "Copied SVG".into(),
            Some(&NoticeOwner::Extension("image-output".into())),
            5.0
        ));
        assert_eq!(notices.message(), Some("Another extension failed"));
    }
}
