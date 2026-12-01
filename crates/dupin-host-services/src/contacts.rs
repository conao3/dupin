//! The `contacts` capability: reading the people in Contacts, never changing them.
//!
//! Reading needs macOS Contacts access. The service only reads its status, which never
//! prompts: while macOS hasn't been asked, a read fails with
//! [`ServiceError::NeedsPermission`], and only the app asks, from a deliberate action such as
//! Request Access or turning on a package that ships off.
//!
//! Each contact comes with the links that reach it: one that shows it in Contacts, and a
//! `mailto:`, `tel:` and `facetime:` URL for each address and number. The service builds them
//! from what it validated, so a row may open them and nothing else of the kind.

use dupin_broker::{OsAccess, OsPermission};
use serde::{Deserialize, Serialize};

use crate::service::{ServiceError, bounded, one_line};

pub const PERMISSION: OsPermission = OsPermission::Contacts;

pub const DEFAULT_CONTACTS: usize = 200;
/// The most contacts one read returns; a package pages through the rest by `offset`.
pub const MAX_CONTACTS: usize = 500;
/// What an extension's row `id` holds, so a contact's ID can be its row's.
pub const MAX_ID_BYTES: usize = 128;
/// What an extension's row title holds, so a name fits its row as it comes.
pub const MAX_NAME_BYTES: usize = 512;
pub const MAX_ORGANIZATION_BYTES: usize = 256;
pub const MAX_LABEL_BYTES: usize = 64;
/// The longest address SMTP delivers to.
pub const MAX_ADDRESS_BYTES: usize = 254;
pub const MAX_NUMBER_BYTES: usize = 64;
/// Of each contact's email addresses, and of its phone numbers.
pub const MAX_ENTRIES: usize = 16;
/// The most text one page holds, so a page of the longest contacts still fits the bridge's
/// reply and a catalogue part of rows made from it; the next page starts where it stopped.
pub const MAX_PAGE_TEXT_BYTES: usize = 256 * 1024;
/// The fewest digits a number dials with.
const MIN_DIGITS: usize = 3;
/// The most: E.164's 15, and room for a trunk or international prefix.
const MAX_DIGITS: usize = 20;

const LINK: &str = "addressbook://";

/// A contact as the backend reads it, before the service bounds it and builds its links.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Card {
    /// The identifier Contacts keeps for it.
    pub id: String,
    /// Its full name as Contacts writes it, empty for a company's card.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub organization: Option<String>,
    #[serde(default)]
    pub emails: Vec<Entry>,
    #[serde(default)]
    pub phones: Vec<Entry>,
}

/// One labelled value of a card: an email address or a phone number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Such as “home” or “mobile”, as this Mac's language writes it.
    #[serde(default)]
    pub label: Option<String>,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    /// Stable while the contact exists, up to [`MAX_ID_BYTES`].
    pub id: String,
    /// One line: the full name, or for a card without one its organisation, first address or
    /// first number.
    pub name: String,
    /// One line, left out when it is the name.
    pub organization: Option<String>,
    pub emails: Vec<Email>,
    pub phones: Vec<Phone>,
    /// Shows the contact in Contacts.
    pub link: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Email {
    pub label: Option<String>,
    pub address: String,
    /// `mailto:` and the address: a new message to it.
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Phone {
    pub label: Option<String>,
    /// As the contact has it, such as “+44 20 7946 0000”.
    pub number: String,
    /// `tel:` and the digits it dials, without an extension.
    pub url: String,
    /// `facetime:` and the same digits.
    pub facetime: String,
}

/// One page of the contacts, and where the next starts, if any follow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page {
    pub contacts: Vec<Contact>,
    pub next: Option<Start>,
}

/// Where a page starts: just after the contact `after` names, wherever it is now, so contacts
/// added or removed before it while a list is read move nothing; without one, at the `offset`th;
/// and once that contact is gone, where it was, the one before `offset`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub offset: usize,
}

/// Where contacts come from: Contacts.framework in `dupin-mac`, [`Fixture`] in tests.
pub trait Contacts: Send + Sync {
    /// macOS's answer for Contacts access, read without prompting.
    fn access(&self) -> OsAccess;
    /// Hands `visit` each card in the order Contacts lists them, until it returns false.
    fn each(&self, visit: &mut dyn FnMut(Card) -> bool) -> Result<(), ServiceError>;
    /// The card with `id`, or none when no contact has it.
    fn card(&self, id: &str) -> Result<Option<Card>, ServiceError>;
}

pub struct Service<C> {
    backend: C,
}

impl<C: Contacts> Service<C> {
    pub fn new(backend: C) -> Self {
        Self { backend }
    }

    /// Up to `limit` contacts from `start`, [`DEFAULT_CONTACTS`] without one, and fewer once
    /// they hold [`MAX_PAGE_TEXT_BYTES`] of text. A card with no valid ID, or nothing to name it
    /// by, is left out, so a page may hold fewer. Reading ends as soon as `stop` says so, as
    /// when the call's deadline passes.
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
            // Every card read was left out: the next page starts past them all.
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

    /// Up to `limit` cards where `start` says, each with its place in the order, and whether
    /// any follow.
    #[allow(clippy::type_complexity)]
    fn from(
        &self,
        start: &Start,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<(Vec<(usize, Card)>, bool), ServiceError> {
        // The contact to start after was the one before `offset`, so once it is gone, the next
        // one has moved into its place.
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
            // Past the page and one more, unless the contact to start after may still come.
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

    /// The contact with `id`, or none when no contact has it.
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
    /// The text the contact carries, as its JSON spells it out.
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
        // Checked whole, so a cut can't drop what makes it undialable.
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

/// `text` as one line of at most `max` bytes, or none when nothing is left.
fn text(text: &str, max: usize) -> Option<String> {
    let line = bounded(one_line(text), max);
    (!line.is_empty()).then_some(line)
}

fn label(label: Option<String>) -> Option<String> {
    text(label.as_deref().unwrap_or_default(), MAX_LABEL_BYTES)
}

/// An identifier as Contacts writes them, such as `410FE041-5C4E-48DA-B4DE-04C15EA3DBAC:ABPerson`,
/// which goes into a link as it is.
pub fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
}

/// One `@` between a non-empty local part and a domain with a dot, at most
/// [`MAX_ADDRESS_BYTES`], with no space, control character or anything that separates or
/// quotes addresses, which a mail client could read as more than one recipient.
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

/// `address` with every byte outside the few a `mailto:` address keeps as written
/// percent-encoded, so nothing in it can add a subject, a body or another recipient.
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

/// The digits `number` dials, with a leading `+`: the whole number, its letters as a phone's
/// keypad spells them (`1-800-FLOWERS`), without an extension or pause written after it
/// (`x12`, `ext. 12`, `,12`, `;ext=12`), which a link can't dial. None when it holds anything
/// else a phone number doesn't, or fewer than [`MIN_DIGITS`] or more than [`MAX_DIGITS`] digits.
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

/// `number` without an extension or pause after it: digits at its end that follow `x`, `ext`,
/// `ext.`, `ext=` or a run of `,` and `;`, after a number of its own.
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

/// The digit a phone's keypad puts `letter` on.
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

/// Fixed cards, in the order Contacts would list them.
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
