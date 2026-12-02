use super::*;

const HOUR: Millis = 3_600_000;
const NOW: Millis = 1_795_420_800_000;
const TODAY: Millis = NOW - 8 * HOUR;

fn reminder(id: &str, title: &str, list: &str) -> Reminder {
    Reminder {
        id: id.into(),
        title: title.into(),
        list: List {
            name: list.into(),
            color: Some("#ff9500".into()),
        },
        due: None,
        priority: None,
        completed: None,
        link: Some(format!("x-apple-reminderkit://REMCDReminder/{id}")),
    }
}

fn due(at: Millis, all_day: bool) -> Option<Due> {
    Some(Due {
        at,
        all_day,
        labels: Labels::default(),
    })
}

fn fixture(access: OsAccess) -> Service<Fixture> {
    Service::new(Fixture::new(
        access,
        NOW,
        vec![
            reminder("bins", "Put the bins out", "Home"),
            Reminder {
                due: due(TODAY - DAY, true),
                ..reminder("passport", "Renew passport", "Personal")
            },
            Reminder {
                due: due(TODAY + 17 * HOUR, false),
                priority: Some(Priority::Low),
                ..reminder("call", "Call the dentist", "Personal")
            },
            Reminder {
                due: due(TODAY + 17 * HOUR, false),
                priority: Some(Priority::High),
                ..reminder("invoice", "Send the invoice", "Work")
            },
            Reminder {
                completed: Some(NOW - HOUR),
                ..reminder("milk", "Buy milk", "Home")
            },
            Reminder {
                completed: Some(TODAY - 2 * DAY),
                ..reminder("plants", "Water the plants", "Home")
            },
            Reminder {
                completed: Some(TODAY - 9 * DAY),
                ..reminder("tax", "File the tax return", "Work")
            },
        ],
    ))
}

fn ids(reminders: &[Reminder]) -> Vec<&str> {
    reminders.iter().map(|reminder| reminder.id.as_str()).collect()
}

fn read(service: &Service<Fixture>, query: Option<&str>, completed_days: u32) -> Vec<Reminder> {
    service
        .list(&Query::new(query, completed_days, None).unwrap(), &|| false)
        .unwrap()
}

#[test]
fn reminders_due_soonest_come_first_and_completed_ones_only_within_the_declared_days() {
    let service = fixture(OsAccess::Allowed);
    assert_eq!(
        ids(&read(&service, None, 0)),
        ["passport", "invoice", "call", "bins"],
        "overdue first, then today's by priority, then those with no due date"
    );
    assert_eq!(
        ids(&read(&service, None, 1)),
        ["passport", "invoice", "call", "bins", "milk"],
        "one day is today"
    );
    assert_eq!(
        ids(&read(&service, None, 3)),
        ["passport", "invoice", "call", "bins", "milk", "plants"]
    );
    assert_eq!(ids(&read(&service, None, 366)).len(), 7);
}

#[test]
fn a_query_matches_every_word_in_the_title_or_list_and_the_limit_keeps_the_first() {
    let service = fixture(OsAccess::Allowed);
    assert_eq!(ids(&read(&service, Some("THE personal"), 0)), ["call"]);
    assert_eq!(ids(&read(&service, Some("home"), 1)), ["bins", "milk"]);
    let first = service
        .list(&Query::new(None, 0, Some(2)).unwrap(), &|| false)
        .unwrap();
    assert_eq!(ids(&first), ["passport", "invoice"]);
}

#[test]
fn completing_marks_the_reminder_completed_and_an_unknown_id_finds_nothing() {
    let service = fixture(OsAccess::Allowed);
    assert_eq!(service.complete("invoice", Authority::granted()), Ok(true));
    let completed = |service: &Service<Fixture>| service.backend.reminders()[3].completed;
    assert_eq!(completed(&service), Some(NOW));
    assert_eq!(service.complete("invoice", Authority::granted()), Ok(true));
    assert_eq!(
        completed(&service),
        Some(NOW),
        "completing it again changes nothing"
    );
    assert!(!ids(&read(&service, None, 0)).contains(&"invoice"));
    assert_eq!(ids(&read(&service, None, 1))[3..], ["invoice", "milk"]);
    assert_eq!(service.complete("missing", Authority::granted()), Ok(false));
    for invalid in ["", "a\nb", &"x".repeat(MAX_ID_BYTES + 1)] {
        assert!(
            matches!(
                service.complete(invalid, Authority::granted()),
                Err(ServiceError::Invalid(_))
            ),
            "{invalid:?}"
        );
    }
}

#[test]
fn neither_reading_nor_completing_runs_without_reminders_access() {
    for (access, expected) in [
        (
            OsAccess::NotDetermined,
            ServiceError::NeedsPermission(OsPermission::Reminders),
        ),
        (
            OsAccess::Denied,
            ServiceError::PermissionDenied(OsPermission::Reminders),
        ),
        (
            OsAccess::Restricted,
            ServiceError::PermissionRestricted(OsPermission::Reminders),
        ),
    ] {
        let service = fixture(access);
        assert_eq!(
            service.list(&Query::new(None, 0, None).unwrap(), &|| false),
            Err(expected.clone())
        );
        assert_eq!(service.complete("invoice", Authority::granted()), Err(expected));
        assert_eq!(service.backend.reminders()[3].completed, None);
    }
    let needs = serde_json::to_value(ServiceError::NeedsPermission(OsPermission::Reminders)).unwrap();
    assert_eq!(needs["code"], "needs-permission");
    assert_eq!(needs["permission"], "reminders");
}

#[test]
fn titles_names_and_links_are_bounded_and_an_id_too_long_to_complete_is_left_out() {
    let long = Reminder {
        title: format!("{}\nsecond line", "é".repeat(MAX_TITLE_BYTES)),
        list: List {
            name: "l".repeat(MAX_TEXT_BYTES + 3),
            color: Some("orange".into()),
        },
        link: Some("x".repeat(MAX_URL_BYTES + 1)),
        ..reminder("long", "", "")
    };
    let unreachable = reminder(&"i".repeat(MAX_ID_BYTES + 1), "Unreachable", "Home");
    let service = Service::new(Fixture::new(OsAccess::Allowed, NOW, vec![long, unreachable]));
    let [listed] = read(&service, None, 0).try_into().unwrap();
    assert!(listed.title.len() <= MAX_TITLE_BYTES && !listed.title.contains('\n'));
    assert_eq!(listed.list.name.len(), MAX_TEXT_BYTES);
    assert_eq!((listed.list.color, listed.link), (None, None));
}

struct TwoReads(Vec<Reminder>, Vec<Reminder>);

impl Reminders for TwoReads {
    fn access(&self) -> OsAccess {
        OsAccess::Allowed
    }
    fn since(&self, _days: u32) -> Result<Millis, ServiceError> {
        Ok(TODAY)
    }
    fn reminders(
        &self,
        _since: Option<Millis>,
        _stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Reminder>, ServiceError> {
        Ok(self.0.iter().chain(&self.1).cloned().collect())
    }
    fn complete(&self, _id: &str, _authority: Authority<'_>) -> Result<bool, ServiceError> {
        Ok(false)
    }
}

#[test]
fn a_reminder_completed_between_the_two_reads_is_listed_once_as_completed() {
    let milk = reminder("milk", "Buy milk", "Home");
    let completed = Reminder {
        completed: Some(NOW - HOUR),
        ..milk.clone()
    };
    let service = Service::new(TwoReads(
        vec![milk, reminder("bins", "Put the bins out", "Home")],
        vec![completed],
    ));
    let listed = service
        .list(&Query::new(None, 1, None).unwrap(), &|| false)
        .unwrap();
    assert_eq!(ids(&listed), ["bins", "milk"]);
    assert_eq!(listed[1].completed, Some(NOW - HOUR));
}

#[test]
fn queries_are_bounded() {
    assert!(Query::new(Some(&"q".repeat(MAX_QUERY_CHARS + 1)), 0, None).is_err());
    assert!(Query::new(None, 0, Some(0)).is_err());
    assert!(Query::new(None, 0, Some(MAX_REMINDERS + 1)).is_err());
    assert!(Query::new(Some(&"q".repeat(MAX_QUERY_CHARS)), 0, Some(MAX_REMINDERS)).is_ok());
}

#[test]
fn eventkit_priorities_read_as_high_medium_and_low() {
    let read: Vec<_> = (0..=10).map(Priority::of).collect();
    use Priority::{High, Low, Medium};
    assert_eq!(
        read,
        [
            None,
            Some(High),
            Some(High),
            Some(High),
            Some(High),
            Some(Medium),
            Some(Low),
            Some(Low),
            Some(Low),
            Some(Low),
            None
        ]
    );
}

#[test]
fn reminders_reach_a_guest_in_milliseconds_with_their_list_and_link() {
    let service = fixture(OsAccess::Allowed);
    let invoice = read(&service, Some("invoice"), 0);
    assert_eq!(
        serde_json::to_value(&invoice[0]).unwrap(),
        serde_json::json!({
            "id": "invoice",
            "title": "Send the invoice",
            "list": { "name": "Work", "color": "#ff9500" },
            "due": {
                "at": TODAY + 17 * HOUR,
                "allDay": false,
                "labels": { "day": "", "time": null, "date": "" }
            },
            "priority": "high",
            "completed": null,
            "link": "x-apple-reminderkit://REMCDReminder/invoice"
        })
    );
}
