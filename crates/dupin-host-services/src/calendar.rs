use dupin_broker::{OsAccess, OsPermission, Scope};
use serde::{Deserialize, Serialize};

use crate::service::{ServiceError, bounded, one_line};

mod meeting;

pub use meeting::{Meeting, NOTES_END_BYTES, Provider};

pub const DEFAULT_EVENTS: usize = 100;
pub const MAX_EVENTS: usize = 500;
pub const MAX_QUERY_CHARS: usize = 200;
pub const MAX_CALENDARS: usize = 32;
pub const MAX_CALENDAR_NAME_BYTES: usize = 256;
pub const MAX_TEXT_BYTES: usize = 1024;
pub const MAX_TITLE_BYTES: usize = 512;
pub const MAX_URL_BYTES: usize = 2048;
const MAX_REDACTED_BYTES: usize = 4 * MAX_TEXT_BYTES;

pub const PERMISSION: OsPermission = OsPermission::Calendars;

pub type Millis = i64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub title: String,
    pub start: Millis,
    pub end: Millis,
    pub all_day: bool,
    pub calendar: CalendarInfo,
    pub location: Option<String>,
    pub url: Option<String>,
    pub link: Option<String>,
    pub meeting: Option<Meeting>,
    pub labels: Labels,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Labels {
    pub day: String,
    pub time: Option<String>,
    pub dates: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarInfo {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Earliest,
    Latest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    start: Millis,
    end: Millis,
    calendars: Option<Vec<String>>,
    terms: Vec<String>,
    limit: usize,
    order: Order,
    joinable: bool,
}

impl Query {
    pub fn new(
        start: Millis,
        end: Millis,
        calendars: Option<Vec<String>>,
        query: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Self, ServiceError> {
        if start >= end {
            return Err(ServiceError::Invalid("the range must end after it starts".into()));
        }
        if let Some(names) = &calendars
            && (names.is_empty()
                || names.len() > MAX_CALENDARS
                || names
                    .iter()
                    .any(|name| name.is_empty() || name.len() > MAX_CALENDAR_NAME_BYTES))
        {
            return Err(ServiceError::Invalid(format!(
                "name 1–{MAX_CALENDARS} calendars of 1–{MAX_CALENDAR_NAME_BYTES} bytes, or leave them out"
            )));
        }
        let query = query.unwrap_or_default();
        if query.chars().count() > MAX_QUERY_CHARS {
            return Err(ServiceError::Invalid(format!(
                "a query is at most {MAX_QUERY_CHARS} characters"
            )));
        }
        let limit = limit.unwrap_or(DEFAULT_EVENTS);
        if !(1..=MAX_EVENTS).contains(&limit) {
            return Err(ServiceError::Invalid(format!("the limit is 1–{MAX_EVENTS}")));
        }
        Ok(Self {
            start,
            end,
            calendars,
            terms: query
                .to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            limit,
            order: Order::Earliest,
            joinable: false,
        })
    }

    pub fn ordered(self, order: Order) -> Self {
        Self { order, ..self }
    }

    pub fn joinable(self, joinable: bool) -> Self {
        Self { joinable, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub past_days: u32,
    pub future_days: u32,
}

impl Bounds {
    pub fn of(scope: &Scope) -> Option<Self> {
        match *scope {
            Scope::Calendar {
                past_days,
                future_days,
            } => Some(Self {
                past_days,
                future_days,
            }),
            _ => None,
        }
    }
}

pub trait Calendars: Send + Sync {
    fn access(&self) -> OsAccess;
    fn day_offset(&self, at: Millis) -> Result<i64, ServiceError>;
    fn events(&self, start: Millis, end: Millis) -> Result<Vec<Event>, ServiceError>;
    fn meetings(&self, events: &mut [Event]) {
        let _ = events;
    }
    fn describe(&self, events: &mut [Event]) {
        let _ = events;
    }
}

pub struct Calendar<C> {
    backend: C,
}

impl<C: Calendars> Calendar<C> {
    pub fn new(backend: C) -> Self {
        Self { backend }
    }

    pub fn days(&self, query: &Query) -> Result<Bounds, ServiceError> {
        let first = self.backend.day_offset(query.start)?;
        let last = self.backend.day_offset(query.end - 1)?;
        let days = |offset: i64| {
            u32::try_from(offset.max(0))
                .map_err(|_| ServiceError::OutOfScope("the range is too far from today".into()))
        };
        Ok(Bounds {
            past_days: days(-first)?,
            future_days: days(last)?,
        })
    }

    pub fn events(&self, query: &Query, bounds: Bounds) -> Result<Vec<Event>, ServiceError> {
        if let Some(error) = ServiceError::from_access(PERMISSION, self.backend.access()) {
            return Err(error);
        }
        let reach = self.days(query)?;
        if reach.past_days > bounds.past_days || reach.future_days > bounds.future_days {
            return Err(ServiceError::OutOfScope(format!(
                "calendar reads are limited to {} days back and {} days ahead",
                bounds.past_days, bounds.future_days
            )));
        }
        let mut events: Vec<Event> = self
            .backend
            .events(query.start, query.end)?
            .into_iter()
            .map(Event::without_meeting_links)
            .filter(|event| {
                event.start < query.end && event.end.max(event.start.saturating_add(1)) > query.start
            })
            .filter(|event| {
                query
                    .calendars
                    .as_ref()
                    .is_none_or(|names| names.contains(&event.calendar.name))
            })
            .filter(|event| {
                let title = event.title.to_lowercase();
                let location = event.location.as_deref().unwrap_or_default().to_lowercase();
                query
                    .terms
                    .iter()
                    .all(|term| title.contains(term) || location.contains(term))
            })
            .collect();
        if query.joinable {
            events.retain(|event| !event.all_day);
            self.backend.meetings(&mut events);
            events.retain(|event| event.meeting.is_some());
            events.sort_by(|a, b| {
                let distance = |event: &Event| event.start.abs_diff(query.start);
                distance(a)
                    .cmp(&distance(b))
                    .then_with(|| a.start.cmp(&b.start))
                    .then_with(|| a.id.cmp(&b.id))
            });
        } else {
            events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
            if query.order == Order::Latest {
                events.reverse();
            }
        }
        events.truncate(query.limit);
        if !query.joinable {
            self.backend.meetings(&mut events);
        }
        self.backend.describe(&mut events);
        Ok(events.into_iter().map(Event::bounded).collect())
    }
}

impl Event {
    pub fn without_meeting_links(self) -> Self {
        let removed = |mut text: String| {
            if text.len() > MAX_REDACTED_BYTES {
                let keep = Meeting::cut_whole(&text, MAX_REDACTED_BYTES).len();
                text.truncate(keep);
            }
            match Meeting::removed_from(&text) {
                std::borrow::Cow::Borrowed(_) => text,
                std::borrow::Cow::Owned(text) => text,
            }
        };
        Self {
            title: removed(self.title),
            url: self.url.filter(|url| !Meeting::named_in(url)),
            location: self.location.map(removed),
            ..self
        }
    }

    fn bounded(self) -> Self {
        Self {
            id: bounded(self.id, MAX_TEXT_BYTES),
            title: bounded(one_line(&self.title), MAX_TITLE_BYTES),
            calendar: CalendarInfo {
                name: bounded(self.calendar.name, MAX_TEXT_BYTES),
                color: self.calendar.color.filter(|color| is_hex_color(color)),
            },
            location: self
                .location
                .filter(|location| !location.trim().is_empty())
                .map(|location| bounded(location, MAX_TEXT_BYTES)),
            url: self.url.filter(|url| url.len() <= MAX_URL_BYTES),
            link: self.link.filter(|link| link.len() <= MAX_URL_BYTES),
            meeting: self
                .meeting
                .and_then(|meeting| Meeting::parse(&meeting.url).filter(|parsed| *parsed == meeting)),
            ..self
        }
    }
}

pub(crate) fn is_hex_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn hex_color(red: f64, green: f64, blue: f64) -> String {
    let byte = |component: f64| (component.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(red), byte(green), byte(blue))
}

const DAY: Millis = 86_400_000;

#[derive(Clone, Debug)]
pub struct Fixture {
    pub access: OsAccess,
    pub today: Millis,
    pub events: Vec<Event>,
}

impl Calendars for Fixture {
    fn access(&self) -> OsAccess {
        self.access
    }

    fn day_offset(&self, at: Millis) -> Result<i64, ServiceError> {
        Ok((at - self.today).div_euclid(DAY))
    }

    fn events(&self, start: Millis, end: Millis) -> Result<Vec<Event>, ServiceError> {
        Ok(self
            .events
            .iter()
            .filter(|event| event.start < end && event.end > start)
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests;
