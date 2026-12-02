use std::sync::OnceLock;

use dupin_host_services::calendar::Meeting;
use objc2_foundation::NSDate;

use super::{Event, Notes};

fn fixture_notes() -> &'static str {
    static NOTES: OnceLock<String> = OnceLock::new();
    NOTES.get_or_init(|| {
        let description =
            "Walk through the new panel, then go over what reviewers said last time. ".repeat(4096);
        format!("{description}\n\n{FIXTURE_MEET_BLOCK}")
    })
}

const FIXTURE_MEET_BLOCK: &str = "\
    -::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-\n\
    Join with Google Meet: https://meet.google.com/abc-defg-hij\n\
    Or dial: (GB) +44 20 3956 0467 PIN: 123 456 789#\n\
    More phone numbers: https://tel.meet/abc-defg-hij?pin=1234567890123\n\n\
    Learn more about Meet at: https://support.google.com/a/users/answer/9282720\n\n\
    Please do not edit this section.\n\
    -::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-";

pub(super) fn fixture_events(now: &NSDate) -> Vec<Event> {
    [
        ("Project planning", "Studio", "", "Work", 7_200, 10_800, false),
        (
            "Design review",
            "Meeting room",
            fixture_notes(),
            "Work",
            28_800,
            30_600,
            false,
        ),
        ("Out of office", "", "", "Personal", 57_600, 144_000, true),
        ("Dentist", "High Street", "", "Personal", 180_000, 181_800, false),
    ]
    .into_iter()
    .map(|(title, location, notes, calendar, start, end, all_day)| Event {
        id: title.replace(' ', "-").to_lowercase(),
        title: title.into(),
        meeting: Meeting::of(None, location),
        notes: (!notes.is_empty()).then_some(Notes::Fixture(notes)),
        location: location.into(),
        calendar: calendar.into(),
        start: now.dateByAddingTimeInterval(f64::from(start)),
        end: now.dateByAddingTimeInterval(f64::from(end)),
        all_day,
        occurrence: None,
        url: None,
        color: None,
    })
    .collect()
}
