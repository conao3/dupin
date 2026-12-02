use std::sync::{Mutex, MutexGuard, PoisonError};

use dupin_broker::{OsAccess, OsPermission};
use serde::{Deserialize, Serialize};

use crate::calendar::Millis;
use crate::service::{Authority, ServiceError, bounded, one_line};

pub const DEFAULT_REMINDERS: usize = 100;
pub const MAX_REMINDERS: usize = 500;
pub const MAX_QUERY_CHARS: usize = 200;
pub const MAX_ID_BYTES: usize = 1024;
pub const MAX_TEXT_BYTES: usize = 1024;
pub const MAX_TITLE_BYTES: usize = 512;
pub const MAX_URL_BYTES: usize = 2048;

pub const PERMISSION: OsPermission = OsPermission::Reminders;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reminder {
    pub id: String,
    pub title: String,
    pub list: List,
    #[serde(default)]
    pub due: Option<Due>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub completed: Option<Millis>,
    #[serde(default)]
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct List {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Due {
    pub at: Millis,
    pub all_day: bool,
    #[serde(default)]
    pub labels: Labels,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Labels {
    pub day: String,
    #[serde(default)]
    pub time: Option<String>,
    pub date: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    High,
    Medium,
    Low,
}

impl Priority {
    pub fn of(priority: usize) -> Option<Self> {
        match priority {
            1..=4 => Some(Self::High),
            5 => Some(Self::Medium),
            6..=9 => Some(Self::Low),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    terms: Vec<String>,
    completed_days: u32,
    limit: usize,
}

impl Query {
    pub fn new(query: Option<&str>, completed_days: u32, limit: Option<usize>) -> Result<Self, ServiceError> {
        let query = query.unwrap_or_default();
        if query.chars().count() > MAX_QUERY_CHARS {
            return Err(ServiceError::Invalid(format!(
                "a query is at most {MAX_QUERY_CHARS} characters"
            )));
        }
        let limit = limit.unwrap_or(DEFAULT_REMINDERS);
        if !(1..=MAX_REMINDERS).contains(&limit) {
            return Err(ServiceError::Invalid(format!("the limit is 1–{MAX_REMINDERS}")));
        }
        Ok(Self {
            terms: query
                .to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            completed_days,
            limit,
        })
    }
}

pub trait Reminders: Send + Sync {
    fn access(&self) -> OsAccess;
    fn since(&self, days: u32) -> Result<Millis, ServiceError>;
    fn reminders(
        &self,
        completed_since: Option<Millis>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Reminder>, ServiceError>;
    fn describe(&self, reminders: &mut [Reminder]) {
        let _ = reminders;
    }
    fn complete(&self, id: &str, authority: Authority<'_>) -> Result<bool, ServiceError>;
}

pub struct Service<R> {
    backend: R,
}

impl<R: Reminders> Service<R> {
    pub fn new(backend: R) -> Self {
        Self { backend }
    }

    fn allowed(&self) -> Result<(), ServiceError> {
        match ServiceError::from_access(PERMISSION, self.backend.access()) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn list(&self, query: &Query, stop: &dyn Fn() -> bool) -> Result<Vec<Reminder>, ServiceError> {
        self.allowed()?;
        let since = match query.completed_days {
            0 => None,
            days => Some(self.backend.since(days)?),
        };
        let mut reminders: Vec<Reminder> = latest(self.backend.reminders(since, stop)?)
            .into_iter()
            .filter(|reminder| reminder.id.len() <= MAX_ID_BYTES)
            .filter(|reminder| match reminder.completed {
                None => true,
                Some(at) => since.is_some_and(|since| at >= since),
            })
            .filter(|reminder| {
                let title = reminder.title.to_lowercase();
                let list = reminder.list.name.to_lowercase();
                query
                    .terms
                    .iter()
                    .all(|term| title.contains(term) || list.contains(term))
            })
            .collect();
        reminders.sort_by(order);
        reminders.truncate(query.limit);
        self.backend.describe(&mut reminders);
        Ok(reminders.into_iter().map(Reminder::bounded).collect())
    }

    pub fn complete(&self, id: &str, authority: Authority<'_>) -> Result<bool, ServiceError> {
        if id.is_empty() || id.len() > MAX_ID_BYTES || id.chars().any(char::is_control) {
            return Err(ServiceError::Invalid(format!(
                "an ID is 1–{MAX_ID_BYTES} bytes without control characters"
            )));
        }
        self.allowed()?;
        self.backend.complete(id, authority)
    }
}

fn latest(reminders: Vec<Reminder>) -> Vec<Reminder> {
    let mut seen = std::collections::HashSet::new();
    let mut kept: Vec<Reminder> = reminders
        .into_iter()
        .rev()
        .filter(|reminder| seen.insert(reminder.id.clone()))
        .collect();
    kept.reverse();
    kept
}

fn order(a: &Reminder, b: &Reminder) -> std::cmp::Ordering {
    let due = |reminder: &Reminder| reminder.due.as_ref().map(|due| due.at);
    let priority = |reminder: &Reminder| reminder.priority.map_or(3, |priority| priority as u8);
    match (a.completed, b.completed) {
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (Some(a_at), Some(b_at)) => b_at.cmp(&a_at),
        (None, None) => match (due(a), due(b)) {
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (a_due, b_due) => a_due.cmp(&b_due),
        }
        .then_with(|| priority(a).cmp(&priority(b))),
    }
    .then_with(|| a.title.cmp(&b.title))
    .then_with(|| a.id.cmp(&b.id))
}

impl Reminder {
    fn bounded(self) -> Self {
        Self {
            title: bounded(one_line(&self.title), MAX_TITLE_BYTES),
            list: List {
                name: bounded(one_line(&self.list.name), MAX_TEXT_BYTES),
                color: self
                    .list
                    .color
                    .filter(|color| crate::calendar::is_hex_color(color)),
            },
            due: self.due.map(|due| Due {
                labels: Labels {
                    day: bounded(due.labels.day, MAX_TEXT_BYTES),
                    time: due.labels.time.map(|time| bounded(time, MAX_TEXT_BYTES)),
                    date: bounded(due.labels.date, MAX_TEXT_BYTES),
                },
                ..due
            }),
            link: self.link.filter(|link| link.len() <= MAX_URL_BYTES),
            ..self
        }
    }
}

const DAY: Millis = 86_400_000;

#[derive(Debug)]
pub struct Fixture {
    access: OsAccess,
    now: Millis,
    reminders: Mutex<Vec<Reminder>>,
}

impl Fixture {
    pub fn new(access: OsAccess, now: Millis, reminders: Vec<Reminder>) -> Self {
        Self {
            access,
            now,
            reminders: Mutex::new(reminders),
        }
    }

    fn reminders(&self) -> MutexGuard<'_, Vec<Reminder>> {
        self.reminders.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Reminders for Fixture {
    fn access(&self) -> OsAccess {
        self.access
    }

    fn since(&self, days: u32) -> Result<Millis, ServiceError> {
        let today = self.now.div_euclid(DAY) * DAY;
        Ok(today - Millis::from(days.saturating_sub(1)) * DAY)
    }

    fn reminders(
        &self,
        completed_since: Option<Millis>,
        _stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Reminder>, ServiceError> {
        Ok(self
            .reminders()
            .iter()
            .filter(|reminder| {
                reminder
                    .completed
                    .is_none_or(|at| completed_since.is_some_and(|since| at >= since))
            })
            .cloned()
            .collect())
    }

    fn complete(&self, id: &str, authority: Authority<'_>) -> Result<bool, ServiceError> {
        let mut reminders = self.reminders();
        let Some(reminder) = reminders.iter_mut().find(|reminder| reminder.id == id) else {
            return Ok(false);
        };
        authority.check()?;
        reminder.completed.get_or_insert(self.now);
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
