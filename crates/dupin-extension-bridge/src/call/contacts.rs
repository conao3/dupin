use std::sync::atomic::Ordering;
use std::time::Instant;

use dupin_broker::{ContactsAccess, Request};
use dupin_host_services::contacts::{MAX_ID_BYTES, Start};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Op, bounded};
use crate::Session;
use crate::services::Failure;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContactsPage {
    after: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContactId {
    id: String,
}

impl Session {
    pub(super) fn contacts(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let contacts = &self.bridge.services.contacts;
        match op.method {
            "list" => {
                let ContactsPage { after, offset, limit } = op.decode()?;
                if let Some(after) = &after {
                    bounded(after, "after", MAX_ID_BYTES)?;
                }
                let start = Start {
                    after,
                    offset: offset.unwrap_or_default() as usize,
                };
                let ended = op.asker.ended;
                let stop = || ended.load(Ordering::Relaxed) || Instant::now() >= op.deadline;
                let permit = self.permit(&Request::Contacts(ContactsAccess::Read), op.asker)?;
                let page = contacts.list(&start, limit.map(|limit| limit as usize), &stop)?;
                self.release(&permit, op.asker)?;
                if let Some(listed) = page.get("contacts").and_then(Value::as_array) {
                    self.issue_links(listed.iter().flat_map(contact_links));
                }
                Ok(page)
            }
            "get" => {
                let ContactId { id } = op.decode()?;
                bounded(&id, "id", MAX_ID_BYTES)?;
                let permit = self.permit(&Request::Contacts(ContactsAccess::Read), op.asker)?;
                let contact = contacts.get(&id)?;
                self.release(&permit, op.asker)?;
                self.issue_links(contact_links(&contact));
                Ok(json!({ "contact": contact }))
            }
            _ => Err(op.unknown()),
        }
    }
}

fn contact_links(contact: &Value) -> impl Iterator<Item = &str> {
    let entries = |field: &'static str| contact.get(field).and_then(Value::as_array).into_iter().flatten();
    contact
        .get("link")
        .into_iter()
        .chain(entries("emails").filter_map(|email| email.get("url")))
        .chain(entries("phones").flat_map(|phone| phone.get("url").into_iter().chain(phone.get("facetime"))))
        .filter_map(Value::as_str)
}
