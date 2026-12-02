use std::sync::atomic::Ordering;
use std::time::Instant;

use dupin_broker::Request;
use dupin_host_services::reminders::{MAX_ID_BYTES, MAX_REMINDERS};
use serde::Deserialize;
use serde_json::{Value, json};

use super::calendar::item_links;
use super::{Op, bounded};
use crate::Session;
use crate::services::Failure;

const MAX_QUERY_BYTES: usize = 4 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Read {
    query: Option<String>,
    completed_days: Option<u32>,
    limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReminderId {
    id: String,
}

impl Session {
    pub(super) fn reminders(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let reminders = &self.bridge.services.reminders;
        match op.method {
            "list" => {
                let Read {
                    query,
                    completed_days,
                    limit,
                } = op.decode()?;
                if let Some(query) = &query {
                    bounded(query, "query", MAX_QUERY_BYTES)?;
                }
                let completed_days = completed_days.unwrap_or(0);
                let permit = self.permit(&Request::RemindersRead { completed_days }, op.asker)?;
                let limit = limit.map_or(MAX_REMINDERS, |limit| (limit as usize).min(MAX_REMINDERS));
                let listed = reminders.list(query.as_deref(), completed_days, limit, &|| {
                    op.asker.ended.load(Ordering::Relaxed) || Instant::now() >= op.deadline
                })?;
                self.release(&permit, op.asker)?;
                self.issue_links(item_links(&listed));
                Ok(json!({ "reminders": listed }))
            }
            "complete" => {
                let ReminderId { id } = op.decode()?;
                bounded(&id, "id", MAX_ID_BYTES)?;
                let permit = self.permit(&Request::RemindersComplete, op.asker)?;
                let completed =
                    self.effect(&permit, op.asker, |authority| reminders.complete(&id, authority))?;
                Ok(json!({ "completed": completed }))
            }
            _ => Err(op.unknown()),
        }
    }
}
