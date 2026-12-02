use dupin_host_services::calendar as service;
use objc2::Message;
use objc2::rc::Retained;
use objc2_foundation::{
    NSCalendar, NSCalendarUnit, NSDate, NSDateFormatter, NSDateIntervalFormatter, NSLocale, NSString,
    NSTimeZone,
};

use super::Event;

pub(super) struct Writers {
    pub(super) key: String,
    days: Days,
    times: Times,
    links: Links,
}

impl Writers {
    pub(super) fn new(now: &NSDate, calendar: &NSCalendar, zone: &NSTimeZone, key: String) -> Self {
        Self {
            days: Days::new(now, calendar, None),
            times: Times::new(now, calendar, zone),
            links: Links::new(zone),
            key,
        }
    }

    pub(super) fn at(&mut self, now: &NSDate) {
        self.days.at(now);
        self.times.at(now);
    }

    pub(super) fn describe(&self, events: &mut [service::Event]) {
        describe(events, &self.days, &self.times, &self.links);
    }
}

thread_local! {
    pub(super) static WRITERS: std::cell::RefCell<Option<Writers>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn describe(events: &mut [service::Event], days: &Days, times: &Times, links: &Links) {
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

pub(crate) struct Days {
    calendar: Retained<NSCalendar>,
    year: isize,
    same_year: Retained<NSDateFormatter>,
    other_year: Retained<NSDateFormatter>,
}

impl Days {
    pub(crate) fn new(now: &NSDate, calendar: &NSCalendar, locale: Option<&NSLocale>) -> Self {
        let zone = calendar.timeZone();
        let formatter = |template: &str| {
            let formatter = NSDateFormatter::new();
            formatter.setTimeZone(Some(&zone));
            if let Some(locale) = locale {
                formatter.setLocale(Some(locale));
            }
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

    pub(crate) fn at(&mut self, now: &NSDate) {
        self.year = self.calendar.component_fromDate(NSCalendarUnit::Year, now);
    }

    pub(crate) fn date(&self, date: &NSDate) -> String {
        if self.calendar.component_fromDate(NSCalendarUnit::Year, date) == self.year {
            self.same_year.stringFromDate(date).to_string()
        } else {
            self.other_year.stringFromDate(date).to_string()
        }
    }
}

pub(super) fn day_number(calendar: &NSCalendar, date: &NSDate) -> usize {
    calendar.ordinalityOfUnit_inUnit_forDate(NSCalendarUnit::Day, NSCalendarUnit::Era, date)
}

pub(super) struct Times {
    pub(super) calendar: Retained<NSCalendar>,
    zone: Retained<NSTimeZone>,
    year: isize,
    pub(super) locale: Option<Retained<NSLocale>>,
    formatters: std::cell::RefCell<Vec<(&'static str, Retained<NSDateIntervalFormatter>)>>,
}

impl Times {
    pub(super) fn new(now: &NSDate, calendar: &NSCalendar, zone: &NSTimeZone) -> Self {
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

    fn within_one_day(&self, event: &Event) -> bool {
        day_number(&self.calendar, &event.start) == day_number(&self.calendar, &last_moment(event))
    }

    pub(super) fn text(&self, event: &Event, heading_day: Option<usize>) -> String {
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

fn last_moment(event: &Event) -> Retained<NSDate> {
    let start = event.start.timeIntervalSince1970();
    let end = event.end.timeIntervalSince1970().max(start);
    NSDate::dateWithTimeIntervalSince1970((end - 1.0).max(start))
}

pub(super) struct Links {
    local: Retained<NSDateFormatter>,
    utc: Retained<NSDateFormatter>,
}

impl Links {
    pub(super) fn new(zone: &NSTimeZone) -> Self {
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

    pub(super) fn url(&self, event: &Event) -> String {
        let id = crate::workspace::encode_url_component(&event.id);
        let occurrence = event.occurrence.as_ref().map_or_else(String::new, |date| {
            let formatter = if event.all_day { &self.local } else { &self.utc };
            format!("{}/", formatter.stringFromDate(date))
        });
        format!("ical://ekevent/{occurrence}{id}?method=show&options=more")
    }
}
