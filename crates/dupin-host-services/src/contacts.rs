use dupin_broker::{OsAccess, OsPermission};
use serde::{Deserialize, Serialize};

use crate::service::{ServiceError, bounded, one_line};

pub const PERMISSION: OsPermission = OsPermission::Contacts;

pub const DEFAULT_CONTACTS: usize = 200;
pub const MAX_CONTACTS: usize = 500;
pub const MAX_ID_BYTES: usize = 128;
pub const MAX_NAME_BYTES: usize = 512;
pub const MAX_ORGANIZATION_BYTES: usize = 256;
pub const MAX_LABEL_BYTES: usize = 64;
pub const MAX_ADDRESS_BYTES: usize = 254;
pub const MAX_NUMBER_BYTES: usize = 64;
pub const MAX_ENTRIES: usize = 16;
pub const MAX_PAGE_TEXT_BYTES: usize = 256 * 1024;
const MIN_DIGITS: usize = 3;
const MAX_DIGITS: usize = 20;

const LINK: &str = "addressbook://";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Card {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub organization: Option<String>,
    #[serde(default)]
    pub emails: Vec<Entry>,
    #[serde(default)]
    pub phones: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(default)]
    pub label: Option<String>,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub organization: Option<String>,
    pub emails: Vec<Email>,
    pub phones: Vec<Phone>,
    pub link: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Email {
    pub label: Option<String>,
    pub address: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Phone {
    pub label: Option<String>,
    pub number: String,
    pub url: String,
    pub facetime: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page {
    pub contacts: Vec<Contact>,
    pub next: Option<Start>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub offset: usize,
}

pub trait Contacts: Send + Sync {
    fn access(&self) -> OsAccess;
    fn each(&self, visit: &mut dyn FnMut(Card) -> bool) -> Result<(), ServiceError>;
    fn card(&self, id: &str) -> Result<Option<Card>, ServiceError>;
}

pub struct Service<C> {
    backend: C,
}

impl<C: Contacts> Service<C> {
    pub fn new(backend: C) -> Self {
        Self { backend }
    }

    pub fn list(
        &self,
        start: &Start,
        limit: Option<usize>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Page, ServiceError> {
        let limit = limit.unwrap_or(DEFAULT_CONTACTS);
        if !(1..=MAX_CONTACTS).contains(&limit) {
            return Err(ServiceError::Invalid(format!("the limit is 1–{MAX_CONTACTS}")));
        }
        if start.after.as_deref().is_some_and(|after| !is_id(after)) {
            return Err(ServiceError::Invalid("`after` must be a contact's `id`".into()));
        }
        self.allowed()?;
        let (cards, more) = self.from(start, limit, stop)?;
        let (mut contacts, mut text, mut read, mut last) = (Vec::new(), 0, 0, None);
        for (index, card) in cards.iter().cloned() {
            if let Some(contact) = Contact::of(card) {
                let bytes = contact.text_bytes();
                if !contacts.is_empty() && text + bytes > MAX_PAGE_TEXT_BYTES {
                    break;
                }
                text += bytes;
                last = Some((index, contact.id.clone()));
                contacts.push(contact);
            }
            read += 1;
        }
        let next = (more || read < cards.len()).then(|| match &last {
            Some((index, id)) => Start {
                after: Some(id.clone()),
                offset: index + 1,
            },
            None => Start {
                after: None,
                offset: match cards.get(read) {
                    Some((index, _)) => *index,
                    None => cards.last().map_or(start.offset, |(index, _)| index + 1),
                },
            },
        });
        Ok(Page { contacts, next })
    }

    #[allow(clippy::type_complexity)]
    fn from(
        &self,
        start: &Start,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<(Vec<(usize, Card)>, bool), ServiceError> {
        let first = match start.after {
            Some(_) => start.offset.saturating_sub(1),
            None => start.offset,
        };
        let (mut index, mut stopped, mut found) = (0, false, false);
        let (mut after, mut at_offset) = (Vec::new(), Vec::new());
        self.backend.each(&mut |card| {
            if stop() {
                stopped = true;
                return false;
            }
            let here = index;
            index += 1;
            if !found && start.after.as_deref() == Some(card.id.as_str()) {
                found = true;
                return true;
            }
            let cards = if found { &mut after } else { &mut at_offset };
            if (found || here >= first) && cards.len() <= limit {
                cards.push((here, card));
            }
            !(cards.len() > limit && (found || start.after.is_none()))
        })?;
        if stopped {
            return Err(ServiceError::Failed(
                "Reading contacts took too long, so it stopped".into(),
            ));
        }
        let mut cards = if found { after } else { at_offset };
        let more = cards.len() > limit;
        cards.truncate(limit);
        Ok((cards, more))
    }

    pub fn get(&self, id: &str) -> Result<Option<Contact>, ServiceError> {
        if !is_id(id) {
            return Err(ServiceError::Invalid(format!(
                "a contact's `id` is 1 to {MAX_ID_BYTES} letters, digits, `-`, `_`, `.` or `:`"
            )));
        }
        self.allowed()?;
        Ok(self
            .backend
            .card(id)?
            .filter(|card| card.id == id)
            .and_then(Contact::of))
    }

    fn allowed(&self) -> Result<(), ServiceError> {
        match ServiceError::from_access(PERMISSION, self.backend.access()) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl Contact {
    fn of(card: Card) -> Option<Self> {
        if !is_id(&card.id) {
            return None;
        }
        let emails: Vec<_> = card
            .emails
            .into_iter()
            .filter_map(Email::of)
            .take(MAX_ENTRIES)
            .collect();
        let phones: Vec<_> = card
            .phones
            .into_iter()
            .filter_map(Phone::of)
            .take(MAX_ENTRIES)
            .collect();
        let organization = text(
            card.organization.as_deref().unwrap_or_default(),
            MAX_ORGANIZATION_BYTES,
        );
        let name = text(&card.name, MAX_NAME_BYTES)
            .or_else(|| organization.clone())
            .or_else(|| emails.first().map(|email| email.address.clone()))
            .or_else(|| phones.first().map(|phone| phone.number.clone()))?;
        Some(Self {
            link: format!("{LINK}{}", card.id),
            organization: organization.filter(|organization| *organization != name),
            id: card.id,
            name,
            emails,
            phones,
        })
    }
}

impl Contact {
    fn text_bytes(&self) -> usize {
        let label = |label: &Option<String>| label.as_ref().map_or(0, String::len);
        self.id.len()
            + self.name.len()
            + self.organization.as_ref().map_or(0, String::len)
            + self.link.len()
            + self
                .emails
                .iter()
                .map(|email| label(&email.label) + email.address.len() + email.url.len())
                .sum::<usize>()
            + self
                .phones
                .iter()
                .map(|phone| {
                    label(&phone.label) + phone.number.len() + phone.url.len() + phone.facetime.len()
                })
                .sum::<usize>()
    }
}

impl Email {
    fn of(entry: Entry) -> Option<Self> {
        let address = entry.value.trim();
        if !is_address(address) {
            return None;
        }
        Some(Self {
            label: label(entry.label),
            url: format!("mailto:{}", encoded(address)),
            address: address.to_owned(),
        })
    }
}

impl Phone {
    fn of(entry: Entry) -> Option<Self> {
        let number = one_line(&entry.value);
        if number.is_empty() || number.len() > MAX_NUMBER_BYTES {
            return None;
        }
        let digits = dialled(&number)?;
        Some(Self {
            label: label(entry.label),
            url: format!("tel:{digits}"),
            facetime: format!("facetime:{digits}"),
            number,
        })
    }
}

fn text(text: &str, max: usize) -> Option<String> {
    let line = bounded(one_line(text), max);
    (!line.is_empty()).then_some(line)
}

fn label(label: Option<String>) -> Option<String> {
    text(label.as_deref().unwrap_or_default(), MAX_LABEL_BYTES)
}

pub fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
}

fn is_address(address: &str) -> bool {
    let Some((local, domain)) = address.rsplit_once('@') else {
        return false;
    };
    address.len() <= MAX_ADDRESS_BYTES
        && !local.is_empty()
        && !local.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !address
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ",;:<>()[]\\\"".contains(ch))
}

fn encoded(address: &str) -> String {
    let mut url = String::with_capacity(address.len());
    for byte in address.bytes() {
        if byte.is_ascii_alphanumeric() || b"@.-_+".contains(&byte) {
            url.push(char::from(byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

fn dialled(number: &str) -> Option<String> {
    let mut dial = String::new();
    for ch in without_extension(number).chars() {
        match ch {
            '0'..='9' => dial.push(ch),
            '+' if dial.is_empty() => dial.push(ch),
            ' ' | '\u{a0}' | '-' | '.' | '(' | ')' | '/' => {}
            letter if letter.is_ascii_alphabetic() => dial.push(keypad(letter)),
            _ => return None,
        }
    }
    let digits = dial.bytes().filter(u8::is_ascii_digit).count();
    (MIN_DIGITS..=MAX_DIGITS).contains(&digits).then_some(dial)
}

fn without_extension(number: &str) -> &str {
    let trimmed = number.trim_end();
    let digits = trimmed.trim_end_matches(|ch: char| ch.is_ascii_digit());
    if digits.len() == trimmed.len() {
        return number;
    }
    let before = digits.trim_end();
    let lower = before.to_ascii_lowercase();
    let marker = ["ext=", "ext.", "ext", "x"]
        .into_iter()
        .find(|marker| lower.ends_with(marker))
        .map(str::len)
        .or_else(|| {
            let pauses = before.len() - before.trim_end_matches([',', ';']).len();
            (pauses > 0).then_some(pauses)
        });
    let Some(marker) = marker else {
        return number;
    };
    let main = before[..before.len() - marker].trim_end_matches([';', ' ', '\u{a0}']);
    if main.bytes().filter(u8::is_ascii_digit).count() < MIN_DIGITS {
        return number;
    }
    main
}

fn keypad(letter: char) -> char {
    match letter.to_ascii_uppercase() {
        'A'..='C' => '2',
        'D'..='F' => '3',
        'G'..='I' => '4',
        'J'..='L' => '5',
        'M'..='O' => '6',
        'P'..='S' => '7',
        'T'..='V' => '8',
        _ => '9',
    }
}

#[derive(Clone, Debug)]
pub struct Fixture {
    pub access: OsAccess,
    pub cards: Vec<Card>,
}

impl Contacts for Fixture {
    fn access(&self) -> OsAccess {
        self.access
    }

    fn each(&self, visit: &mut dyn FnMut(Card) -> bool) -> Result<(), ServiceError> {
        for card in &self.cards {
            if !visit(card.clone()) {
                break;
            }
        }
        Ok(())
    }

    fn card(&self, id: &str) -> Result<Option<Card>, ServiceError> {
        Ok(self.cards.iter().find(|card| card.id == id).cloned())
    }
}

#[cfg(test)]
mod tests;
