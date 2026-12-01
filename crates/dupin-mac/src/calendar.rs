use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use dupin_host_services::calendar::{self as service, CalendarInfo, Calendars, Meeting, Millis};
use dupin_host_services::{OsAccess, ServiceError};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{Message, class, msg_send};
use objc2_event_kit::{EKAuthorizationStatus, EKCalendar, EKEvent, EKEventStatus, EKEventStore};
use objc2_foundation::{
    NSArray, NSCalendar, NSCalendarUnit, NSDate, NSDateFormatter, NSDateIntervalFormatter, NSLocale,
    NSString, NSTimeZone, NSURL,
};

use crate::privacy::{Permission, Prompts, calendar_authorization};

/// When the fixture events are laid out around, in milliseconds: 23 November 2026, 08:00 UTC.
pub const FIXTURE_CLOCK: i64 = 1_795_420_800_000;
const FIXTURE_NOW: f64 = FIXTURE_CLOCK as f64 / 1000.0;

thread_local! {
    static STORE: Retained<EKEventStore> = unsafe { EKEventStore::new() };
}

enum Source {
    EventKit(Prompts),
    Fixtures,
}

/// Calendar events for the extension `calendar` service: EventKit's, or fixed ones for tests and
/// headless runs.
pub struct EventStore(Source);

impl EventStore {
    pub fn new(access: Prompts) -> Self {
        Self(Source::EventKit(access))
    }

    pub fn fixtures() -> Self {
        Self(Source::Fixtures)
    }
}

struct Event {
    id: String,
    title: String,
    location: String,
    calendar: String,
    start: Retained<NSDate>,
    end: Retained<NSDate>,
    all_day: bool,
    occurrence: Option<Retained<NSDate>>,
    url: Option<String>,
    /// Its video call, when its URL or location names one.
    meeting: Option<Meeting>,
    /// Where to look for one otherwise, which `meetings` reads only for the events a read
    /// returns.
    notes: Option<Notes>,
    color: Option<String>,
}

/// An event's notes, left unread until they are needed: reading and scanning them for every
/// event in a search's range would cost each keystroke more than matching does.
enum Notes {
    EventKit(Retained<EKEvent>),
    Fixture(&'static str),
}

/// What an event's notes were found to name, by the event and when it last changed, since a
/// keystroke reads the same events as the one before. Only Dupin's own process holds it.
static MEETINGS: Mutex<Option<HashMap<Kept, Option<Meeting>>>> = Mutex::new(None);
/// An event by the id the service gives it and when it last changed, in milliseconds.
type Kept = (String, i64);
const MAX_KEPT_MEETINGS: usize = 1024;

impl Notes {
    fn meeting(&self, id: &str) -> Option<Meeting> {
        let event = match self {
            Self::Fixture(notes) => return Meeting::in_notes(notes),
            Self::EventKit(event) => event,
        };
        // SAFETY: `lastModifiedDate` takes no arguments and returns a date or nil.
        let modified = unsafe { event.lastModifiedDate() }.map(|date| millis(&date));
        let key = modified.map(|modified| (id.to_owned(), modified));
        let mut kept = MEETINGS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(found) = key.as_ref().and_then(|key| kept.as_ref()?.get(key)) {
            return found.clone();
        }
        // SAFETY: `notes` takes no arguments and returns a string or nil, as declared.
        let found = unsafe { event.notes() }.and_then(|notes| meeting_in(&notes));
        if let Some(key) = key {
            let kept = kept.get_or_insert_with(HashMap::new);
            if kept.len() >= MAX_KEPT_MEETINGS {
                kept.clear();
            }
            kept.insert(key, found.clone());
        }
        found
    }
}

/// The meeting `notes` name, converting only the ends [`Meeting::in_notes`] looks through.
fn meeting_in(notes: &NSString) -> Option<Meeting> {
    // UTF-16 units, each at least one byte of UTF-8.
    let window = service::NOTES_END_BYTES;
    let length = notes.length();
    if length <= 2 * window {
        return Meeting::in_notes(&notes.to_string());
    }
    // Never split a surrogate pair, which would leave half a character on either side.
    let boundary = |at: usize| {
        let unit = notes.characterAtIndex(at);
        if (0xdc00..0xe000).contains(&unit) {
            at + 1
        } else {
            at
        }
    };
    let head = notes.substringToIndex(boundary(window)).to_string();
    let tail = notes.substringFromIndex(boundary(length - window)).to_string();
    // Cut to the same bytes `Meeting::in_notes` looks through, whatever the script.
    let head = &head[..head.floor_char_boundary(window)];
    let tail = &tail[tail.ceil_char_boundary(tail.len().saturating_sub(window))..];
    Meeting::in_note_ends(head, tail)
}

thread_local! {
    /// The notes of the last read's events without a call in their URL or location, by the id
    /// the service gives the event, for the `meetings` that follows the read on this thread.
    static UNREAD_NOTES: std::cell::RefCell<HashMap<String, Notes>> =
        std::cell::RefCell::default();
}

fn read_events(
    store: &EKEventStore,
    start: &NSDate,
    end: &NSDate,
    cancelled: &dyn Fn() -> bool,
) -> Vec<Event> {
    let events: Option<Retained<NSArray<EKEvent>>> = unsafe {
        let predicate = store.predicateForEventsWithStartDate_endDate_calendars(start, end, None);
        msg_send![store, eventsMatchingPredicate: &*predicate]
    };
    events
        .iter()
        .flat_map(|events| events.iter())
        .take_while(|_| !cancelled())
        .filter_map(|event| unsafe {
            if event.status() == EKEventStatus::Canceled {
                return None;
            }
            let start: Option<Retained<NSDate>> = msg_send![&*event, startDate];
            let end: Option<Retained<NSDate>> = msg_send![&*event, endDate];
            let title: Option<Retained<NSString>> = msg_send![&*event, title];
            let url: Option<Retained<NSURL>> = msg_send![&*event, URL];
            let url = url
                .and_then(|url| url.absoluteString())
                .map(|url| url.to_string());
            let location = event
                .location()
                .map_or_else(String::new, |location| location.to_string());
            let meeting = Meeting::of(url.as_deref(), &location);
            let calendar = event.calendar();
            Some(Event {
                id: event.calendarItemIdentifier().to_string(),
                title: title.map_or_else(String::new, |title| title.to_string()),
                notes: meeting.is_none().then(|| Notes::EventKit(event.retain())),
                meeting,
                location,
                url,
                color: calendar.as_deref().and_then(color),
                calendar: calendar.map_or_else(|| "Calendar".into(), |calendar| calendar.title().to_string()),
                start: start?,
                end: end?,
                all_day: event.isAllDay(),
                occurrence: event.occurrenceDate(),
            })
        })
        .collect()
}

/// The calendar's color in sRGB.
fn color(calendar: &EKCalendar) -> Option<String> {
    // SAFETY: `color` and the NSColor methods below take no arguments but the color space and
    // return an object or a CGFloat, as declared.
    unsafe {
        let color: Option<Retained<AnyObject>> = msg_send![calendar, color];
        let space: Option<Retained<AnyObject>> = msg_send![class!(NSColorSpace), sRGBColorSpace];
        let srgb: Option<Retained<AnyObject>> = msg_send![&*color?, colorUsingColorSpace: &*space?];
        let srgb = srgb?;
        let red: f64 = msg_send![&*srgb, redComponent];
        let green: f64 = msg_send![&*srgb, greenComponent];
        let blue: f64 = msg_send![&*srgb, blueComponent];
        Some(service::hex_color(red, green, blue))
    }
}

/// The extension `calendar` capability. It only reads Calendars access, never requests it:
/// the app asks on enable or a deliberate action routed from it.
impl Calendars for EventStore {
    fn access(&self) -> OsAccess {
        match &self.0 {
            Source::EventKit(access) => access.status(Permission::Calendars).os_access(),
            Source::Fixtures => OsAccess::Allowed,
        }
    }

    fn day_offset(&self, at: Millis) -> Result<i64, ServiceError> {
        autoreleasepool(|_| {
            let (now, calendar) = self.clock();
            let day = |date: &NSDate| day_number(&calendar, date) as i64;
            Ok(day(&date(at)) - day(&now))
        })
    }

    fn events(&self, start: Millis, end: Millis) -> Result<Vec<service::Event>, ServiceError> {
        autoreleasepool(|_| {
            let events = match &self.0 {
                Source::EventKit(_) => {
                    let events = STORE.with(|store| read_events(store, &date(start), &date(end), &|| false));
                    // EventKit answers with no events when access was taken away meanwhile.
                    if calendar_authorization() != EKAuthorizationStatus::FullAccess {
                        return Err(ServiceError::PermissionDenied(service::PERMISSION));
                    }
                    events
                }
                Source::Fixtures => fixture_events(&self.clock().0),
            };
            let mut unread = HashMap::new();
            let events = events
                .into_iter()
                .map(|mut event| {
                    let notes = event.notes.take();
                    let event = event.into_service();
                    if let Some(notes) = notes {
                        unread.insert(event.id.clone(), notes);
                    }
                    event
                })
                .collect();
            UNREAD_NOTES.set(unread);
            Ok(events)
        })
    }

    fn meetings(&self, events: &mut [service::Event]) {
        UNREAD_NOTES.with_borrow(|unread| {
            autoreleasepool(|_| {
                for event in events.iter_mut() {
                    if let Some(notes) = unread.get(&event.id) {
                        event.meeting = notes.meeting(&event.id);
                    }
                }
            });
        });
    }

    fn describe(&self, events: &mut [service::Event]) {
        // The read is over: nothing is left to look up in the notes it kept.
        drop(UNREAD_NOTES.take());
        if events.is_empty() {
            return;
        }
        autoreleasepool(|_| {
            let (now, calendar) = self.clock();
            let zone = calendar.timeZone();
            let key = format!(
                "{} {} {}",
                zone.name(),
                NSLocale::currentLocale().localeIdentifier(),
                calendar.calendarIdentifier()
            );
            WRITERS.with_borrow_mut(|kept| {
                let writers = match kept {
                    Some(writers) if writers.key == key => {
                        writers.days.at(&now);
                        writers.times.at(&now);
                        writers
                    }
                    _ => kept.insert(Writers {
                        days: Days::new(&now, &calendar),
                        times: Times::new(&now, &calendar, &zone),
                        links: Links::new(&zone),
                        key,
                    }),
                };
                describe(events, &writers.days, &writers.times, &writers.links);
            });
        })
    }
}

/// What `describe` writes dates and links with, kept for as long as the time zone, locale and
/// calendar stay the same: building a date formatter takes far longer than using it.
struct Writers {
    key: String,
    days: Days,
    times: Times,
    links: Links,
}

thread_local! {
    static WRITERS: std::cell::RefCell<Option<Writers>> = const { std::cell::RefCell::new(None) };
}

fn describe(events: &mut [service::Event], days: &Days, times: &Times, links: &Links) {
    for event in events {
        let local = Event::from_service(event);
        event.link = Some(links.url(&local));
        event.labels = service::Labels {
            day: days.date(&local.start),
            time: times
                .within_one_day(&local)
                .then(|| times.text(&local, Some(day_number(&times.calendar, &local.start)))),
            dates: times.text(&local, None),
        };
    }
}

impl EventStore {
    /// Now and the user's calendar, or the fixtures' fixed time in UTC.
    fn clock(&self) -> (Retained<NSDate>, Retained<NSCalendar>) {
        let calendar = NSCalendar::currentCalendar();
        match self.0 {
            Source::EventKit(_) => (NSDate::date(), calendar),
            Source::Fixtures => {
                calendar.setTimeZone(&NSTimeZone::timeZoneForSecondsFromGMT(0));
                (NSDate::dateWithTimeIntervalSince1970(FIXTURE_NOW), calendar)
            }
        }
    }
}

fn date(at: Millis) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(at as f64 / 1000.0)
}

fn millis(date: &NSDate) -> Millis {
    (date.timeIntervalSince1970() * 1000.0).round() as Millis
}

impl Event {
    /// Its `id` names the EventKit event and, after the last `:`, the occurrence.
    fn into_service(self) -> service::Event {
        let occurrence = self.occurrence.as_ref().unwrap_or(&self.start);
        service::Event {
            link: None,
            labels: service::Labels::default(),
            id: format!("{}:{}", self.id, millis(occurrence)),
            start: millis(&self.start),
            end: millis(&self.end),
            all_day: self.all_day,
            calendar: CalendarInfo {
                name: self.calendar,
                color: self.color,
            },
            location: Some(self.location).filter(|location| !location.is_empty()),
            url: self.url,
            meeting: self.meeting,
            title: self.title,
        }
    }

    /// What dates and links are written from.
    fn from_service(event: &service::Event) -> Self {
        let (id, occurrence) = event
            .id
            .rsplit_once(':')
            .and_then(|(id, at)| Some((id, date(at.parse().ok()?))))
            .map_or((event.id.as_str(), None), |(id, at)| (id, Some(at)));
        Self {
            id: id.into(),
            title: String::new(),
            location: String::new(),
            calendar: String::new(),
            start: date(event.start),
            end: date(event.end),
            all_day: event.all_day,
            occurrence,
            url: None,
            meeting: None,
            notes: None,
            color: None,
        }
    }
}

/// The day an event starts, as a section heading names it.
struct Days {
    calendar: Retained<NSCalendar>,
    year: isize,
    same_year: Retained<NSDateFormatter>,
    other_year: Retained<NSDateFormatter>,
}

impl Days {
    /// Writes dates in `calendar`'s time zone.
    fn new(now: &NSDate, calendar: &NSCalendar) -> Self {
        let zone = calendar.timeZone();
        let formatter = |template: &str| {
            let formatter = NSDateFormatter::new();
            formatter.setTimeZone(Some(&zone));
            formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str(template));
            formatter
        };
        Self {
            calendar: calendar.retain(),
            year: calendar.component_fromDate(NSCalendarUnit::Year, now),
            same_year: formatter("EEEEdMMMM"),
            other_year: formatter("EEEEdMMMMy"),
        }
    }

    fn at(&mut self, now: &NSDate) {
        self.year = self.calendar.component_fromDate(NSCalendarUnit::Year, now);
    }

    /// The weekday and date, with the year when it isn't this year.
    fn date(&self, date: &NSDate) -> String {
        if self.calendar.component_fromDate(NSCalendarUnit::Year, date) == self.year {
            self.same_year.stringFromDate(date).to_string()
        } else {
            self.other_year.stringFromDate(date).to_string()
        }
    }
}

fn day_number(calendar: &NSCalendar, date: &NSDate) -> usize {
    calendar.ordinalityOfUnit_inUnit_forDate(NSCalendarUnit::Day, NSCalendarUnit::Era, date)
}

/// Formats when an event happens, leaving out what its section heading already says.
struct Times {
    calendar: Retained<NSCalendar>,
    zone: Retained<NSTimeZone>,
    year: isize,
    /// The locale's, unless set.
    locale: Option<Retained<NSLocale>>,
    /// One formatter for each template, since setting a template works the pattern out again.
    formatters: std::cell::RefCell<Vec<(&'static str, Retained<NSDateIntervalFormatter>)>>,
}

impl Times {
    fn new(now: &NSDate, calendar: &NSCalendar, zone: &NSTimeZone) -> Self {
        Self {
            calendar: calendar.retain(),
            zone: zone.retain(),
            year: calendar.component_fromDate(NSCalendarUnit::Year, now),
            locale: None,
            formatters: std::cell::RefCell::default(),
        }
    }

    fn between(&self, template: &'static str, from: &NSDate, to: &NSDate) -> String {
        let mut formatters = self.formatters.borrow_mut();
        let formatter = match formatters.iter().find(|(made, _)| *made == template) {
            Some((_, formatter)) => formatter,
            None => {
                let formatter = NSDateIntervalFormatter::new();
                formatter.setTimeZone(Some(&self.zone));
                formatter.setCalendar(Some(&self.calendar));
                formatter.setLocale(self.locale.as_deref());
                formatter.setDateTemplate(Some(&NSString::from_str(template)));
                &formatters.push_mut((template, formatter)).1
            }
        };
        formatter.stringFromDate_toDate(from, to).to_string()
    }

    fn at(&mut self, now: &NSDate) {
        self.year = self.calendar.component_fromDate(NSCalendarUnit::Year, now);
    }

    /// Whether the event starts and ends on one day, counting one that ends at midnight as
    /// the day before's.
    fn within_one_day(&self, event: &Event) -> bool {
        day_number(&self.calendar, &event.start) == day_number(&self.calendar, &last_moment(event))
    }

    /// Only the time when the event falls within `heading_day`, the day its section names;
    /// otherwise the dates too, with the year when it is not the current one.
    fn text(&self, event: &Event, heading_day: Option<usize>) -> String {
        let start = event.start.timeIntervalSince1970();
        let end = NSDate::dateWithTimeIntervalSince1970(event.end.timeIntervalSince1970().max(start));
        let last = last_moment(event);
        let first_day = day_number(&self.calendar, &event.start);
        let one_day = self.within_one_day(event);
        let between = |template, from: &NSDate, to: &NSDate| self.between(template, from, to);
        let range = |template, to: &NSDate| between(template, &event.start, to);
        if one_day && heading_day == Some(first_day) {
            return if event.all_day {
                "All day".into()
            } else if day_number(&self.calendar, &end) == first_day {
                range("jmm", &end)
            } else {
                // The formatter spells out both dates whenever the range crosses midnight.
                let time = |date: &NSDate| between("jmm", date, date);
                format!("{}\u{2009}–\u{2009}{}", time(&event.start), time(&end))
            };
        }
        let other_year = [&*event.start, &*last]
            .into_iter()
            .any(|date| self.calendar.component_fromDate(NSCalendarUnit::Year, date) != self.year);
        if event.all_day {
            format!(
                "{} · All day",
                range(if other_year { "dMMMy" } else { "dMMM" }, &last)
            )
        } else {
            range(if other_year { "dMMMyjmm" } else { "dMMMjmm" }, &end)
        }
    }
}

/// All-day events end at the start of the next day, and a timed event that ends at midnight
/// belongs to the day before.
fn last_moment(event: &Event) -> Retained<NSDate> {
    let start = event.start.timeIntervalSince1970();
    let end = event.end.timeIntervalSince1970().max(start);
    NSDate::dateWithTimeIntervalSince1970((end - 1.0).max(start))
}

/// Calendar links, which name an occurrence by a date stamp: a local one for floating all-day
/// occurrences, otherwise UTC.
struct Links {
    local: Retained<NSDateFormatter>,
    utc: Retained<NSDateFormatter>,
}

impl Links {
    fn new(zone: &NSTimeZone) -> Self {
        let stamp = |zone: &NSTimeZone| {
            let formatter = NSDateFormatter::new();
            formatter.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(&NSString::from_str(
                "en_US_POSIX",
            ))));
            formatter.setTimeZone(Some(zone));
            formatter.setDateFormat(Some(&NSString::from_str("yyyyMMdd'T'HHmmss'Z'")));
            formatter
        };
        Self {
            local: stamp(zone),
            utc: stamp(&NSTimeZone::timeZoneForSecondsFromGMT(0)),
        }
    }

    fn url(&self, event: &Event) -> String {
        let id = crate::workspace::encode_url_component(&event.id);
        let occurrence = event.occurrence.as_ref().map_or_else(String::new, |date| {
            let formatter = if event.all_day { &self.local } else { &self.utc };
            format!("{}/", formatter.stringFromDate(date))
        });
        format!("ical://ekevent/{occurrence}{id}?method=show&options=more")
    }
}

/// Design review's notes: a long description, as people paste into an invitation, then the
/// block Google Calendar adds to an event it syncs, so headless runs and the latency benchmark
/// pay what reading long notes costs.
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

fn fixture_events(now: &NSDate) -> Vec<Event> {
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

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    /// Runs `check` with fixture events and an en_GB `Times` whose zone is `offset` from GMT.
    fn with_times(offset: isize, check: impl FnOnce(&Times, &NSDate, Vec<Event>)) {
        let now = NSDate::dateWithTimeIntervalSince1970(FIXTURE_NOW);
        let zone = NSTimeZone::timeZoneForSecondsFromGMT(offset);
        let calendar = NSCalendar::currentCalendar();
        calendar.setTimeZone(&zone);
        let mut times = Times::new(&now, &calendar, &zone);
        times.locale = Some(NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_GB")));
        check(&times, &now, fixture_events(&now));
    }

    fn day_of(times: &Times, event: &Event) -> Option<usize> {
        Some(day_number(&times.calendar, &event.start))
    }

    #[test]
    fn times_use_the_output_zone() {
        with_times(-8 * 3600, |times, _, events| {
            let timed = times.text(&events[0], None);
            assert!(timed.contains("02:00") && timed.contains("03:00"), "{timed}");
        });
    }

    #[test]
    fn rows_under_their_own_day_show_only_the_time() {
        with_times(0, |times, now, mut events| {
            let timed = times.text(&events[0], day_of(times, &events[0]));
            assert_eq!(timed, "10:00\u{2009}–\u{2009}11:00");
            assert_eq!(times.text(&events[2], day_of(times, &events[2])), "All day");

            events[1].end = now.dateByAddingTimeInterval(16.0 * 3600.0);
            let until_midnight = times.text(&events[1], day_of(times, &events[1]));
            assert_eq!(until_midnight, "16:00\u{2009}–\u{2009}00:00");
        });
    }

    #[test]
    fn rows_without_their_day_as_heading_show_the_dates() {
        with_times(0, |times, now, mut events| {
            let today = day_of(times, &events[0]);
            let earlier = times.text(&events[0], None);
            assert!(
                earlier.contains("23 Nov") && earlier.contains("10:00"),
                "{earlier}"
            );
            assert!(!earlier.contains("2026"), "{earlier}");

            let all_day = times.text(&events[2], None);
            assert!(all_day.contains("24 Nov") && !all_day.contains("25"), "{all_day}");
            assert!(all_day.ends_with(" · All day"), "{all_day}");

            let tomorrow = day_of(times, &events[2]);
            events[2].end = events[2].end.dateByAddingTimeInterval(86_400.0);
            let days = times.text(&events[2], tomorrow);
            assert!(days.contains("24") && days.contains("25 Nov"), "{days}");
            assert!(days.ends_with(" · All day"), "{days}");

            events[1].start = now.dateByAddingTimeInterval(14.0 * 3600.0);
            events[1].end = now.dateByAddingTimeInterval(18.0 * 3600.0);
            let overnight = times.text(&events[1], today);
            assert!(
                overnight.contains("23 Nov") && overnight.contains("24 Nov"),
                "{overnight}"
            );

            events[3].start = now.dateByAddingTimeInterval(365.0 * 86_400.0);
            events[3].end = events[3].start.dateByAddingTimeInterval(1800.0);
            let next_year = times.text(&events[3], None);
            assert!(next_year.contains("2027"), "{next_year}");
        });
    }

    #[test]
    fn long_notes_are_converted_only_at_their_ends() {
        let meet = "https://meet.google.com/abc-defg-hij";
        let window = service::NOTES_END_BYTES;
        // An emoji is a surrogate pair, whose halves the window must not split.
        let notes = format!("{}😀{}{meet}", "x".repeat(window - 1), "y".repeat(3 * window));
        assert_eq!(
            meeting_in(&NSString::from_str(&notes)).map(|meeting| meeting.url),
            Some(meet.into())
        );
        let start = format!("{meet} {}", "y".repeat(3 * window));
        assert_eq!(
            meeting_in(&NSString::from_str(&start)).map(|meeting| meeting.url),
            Some(meet.into())
        );
        let middle = format!("{}{meet}{}", "y".repeat(2 * window), "y".repeat(2 * window));
        assert_eq!(meeting_in(&NSString::from_str(&middle)), None);
        // Japanese takes three bytes a character: the link is past the first 8 KiB.
        let japanese = format!("{}{meet}{}", "会".repeat(window / 2), "y".repeat(3 * window));
        assert_eq!(
            meeting_in(&NSString::from_str(&japanese)),
            Meeting::in_notes(&japanese)
        );
        assert_eq!(Meeting::in_notes(&japanese), None);
    }

    #[test]
    fn calendar_links_escape_ids_and_include_recurring_occurrences() {
        let now = NSDate::dateWithTimeIntervalSince1970(FIXTURE_NOW);
        let mut events = fixture_events(&now);
        let event = &mut events[0];
        event.id = "shared/meeting?".into();
        let zone = NSTimeZone::timeZoneForSecondsFromGMT(3600);
        assert_eq!(
            Links::new(&zone).url(event),
            "ical://ekevent/shared%2Fmeeting%3F?method=show&options=more"
        );
        event.occurrence = Some(event.start.clone());
        assert_eq!(
            Links::new(&zone).url(event),
            "ical://ekevent/20261123T100000Z/shared%2Fmeeting%3F?method=show&options=more"
        );
    }

    #[test]
    fn the_extension_service_reads_fixture_events_within_the_declared_days() {
        use dupin_host_services::calendar::{Bounds, Calendar, Query};

        let service = Calendar::new(EventStore::fixtures());
        let base = FIXTURE_NOW as Millis * 1000;
        let query = Query::new(base, base + 2 * 86_400_000, None, Some("review"), None).unwrap();
        assert_eq!(
            service.days(&query).unwrap(),
            Bounds {
                past_days: 0,
                future_days: 2
            }
        );
        let events = service
            .events(
                &query,
                Bounds {
                    past_days: 0,
                    future_days: 2,
                },
            )
            .unwrap();
        assert_eq!(
            events
                .iter()
                .map(|event| event.title.as_str())
                .collect::<Vec<_>>(),
            ["Design review"]
        );
        assert_eq!(
            events[0].meeting.as_ref().map(|meeting| meeting.url.as_str()),
            Some("https://meet.google.com/abc-defg-hij"),
            "the Meet link Google wrote into the notes, without the notes"
        );
        assert_matches!(
            service.events(
                &query,
                Bounds {
                    past_days: 0,
                    future_days: 1,
                }
            ),
            Err(ServiceError::OutOfScope(_))
        );
    }

    /// `event` as the extension service hands it over, written in en_GB and UTC.
    fn service_event(event: Event) -> service::Event {
        let now = NSDate::dateWithTimeIntervalSince1970(FIXTURE_NOW);
        let zone = NSTimeZone::timeZoneForSecondsFromGMT(0);
        let calendar = NSCalendar::currentCalendar();
        calendar.setTimeZone(&zone);
        let days = Days::new(&now, &calendar);
        let mut times = Times::new(&now, &calendar, &zone);
        times.locale = Some(NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_GB")));
        let mut events = [event.into_service()];
        describe(&mut events, &days, &times, &Links::new(&zone));
        let [event] = events;
        event
    }

    #[test]
    fn events_reach_extensions_in_milliseconds_with_occurrence_ids() {
        let now = NSDate::dateWithTimeIntervalSince1970(FIXTURE_NOW);
        let mut events = fixture_events(&now).into_iter();
        let mut planning = events.next().unwrap();
        planning.url = Some("https://example.com/plan".into());
        planning.color = Some("#1badf8".into());
        planning.occurrence = Some(now.clone());
        let base = FIXTURE_NOW as Millis * 1000;
        let planning = service_event(planning);
        assert_eq!(
            (
                planning.id.as_str(),
                planning.title.as_str(),
                planning.start,
                planning.end,
                planning.all_day,
                &planning.calendar,
                planning.location.as_deref(),
                planning.url.as_deref(),
            ),
            (
                format!("project-planning:{base}").as_str(),
                "Project planning",
                base + 7_200_000,
                base + 10_800_000,
                false,
                &CalendarInfo {
                    name: "Work".into(),
                    color: Some("#1badf8".into()),
                },
                Some("Studio"),
                Some("https://example.com/plan"),
            )
        );
        assert_eq!(planning.meeting, None);
        let holiday = service_event(events.nth(1).unwrap());
        assert!(holiday.all_day);
        assert_eq!(holiday.location, None);
        assert_eq!(holiday.start, base + 57_600_000);
        assert_eq!(millis(&date(holiday.start)), holiday.start);
    }

    #[test]
    fn events_carry_their_calendar_link_and_dates_as_the_mac_writes_them() {
        let now = NSDate::dateWithTimeIntervalSince1970(FIXTURE_NOW);
        let mut events = fixture_events(&now).into_iter();
        let mut planning = events.next().unwrap();
        planning.occurrence = Some(planning.start.clone());
        let planning = service_event(planning);
        assert_eq!(
            planning.link.as_deref(),
            Some("ical://ekevent/20261123T100000Z/project-planning?method=show&options=more")
        );
        assert_eq!(
            planning.labels.time.as_deref(),
            Some("10:00\u{2009}–\u{2009}11:00")
        );
        let dates = &planning.labels.dates;
        assert!(dates.contains("23 Nov") && dates.contains("10:00"), "{dates}");
        assert!(planning.labels.day.contains("23"), "{:?}", planning.labels);

        let holiday = service_event(events.nth(1).unwrap());
        assert_eq!(holiday.labels.time.as_deref(), Some("All day"));
        assert!(
            holiday.labels.dates.ends_with(" · All day"),
            "{:?}",
            holiday.labels
        );
        assert!(holiday.labels.day.contains("24"), "{:?}", holiday.labels);

        let mut overnight = events.next().unwrap();
        overnight.end = overnight.start.dateByAddingTimeInterval(86_400.0);
        let overnight = service_event(overnight);
        assert_eq!(overnight.labels.time, None);
        assert!(
            overnight.labels.dates.contains("26 Nov"),
            "{:?}",
            overnight.labels
        );
    }
}
