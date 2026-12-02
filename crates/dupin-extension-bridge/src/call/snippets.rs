use dupin_broker::Request;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Op, bounded};
use crate::Session;
use crate::services::{Failure, SnippetDraft};

const MAX_FIELD_BYTES: usize = 1024;
const MAX_TEXT_BYTES: usize = 128 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SnippetArgs {
    keyword: String,
    name: Option<String>,
    text: String,
    replaces: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keyword {
    keyword: String,
}

impl Session {
    pub(super) fn snippets(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let snippets = &self.bridge.services.snippets;
        match op.method {
            "save" => {
                let SnippetArgs {
                    keyword,
                    name,
                    text,
                    replaces,
                } = op.decode()?;
                bounded(&keyword, "keyword", MAX_FIELD_BYTES)?;
                bounded(name.as_deref().unwrap_or_default(), "name", MAX_FIELD_BYTES)?;
                bounded(&text, "text", MAX_TEXT_BYTES)?;
                bounded(
                    replaces.as_deref().unwrap_or_default(),
                    "replaces",
                    MAX_FIELD_BYTES,
                )?;
                let permit = self.permit(&Request::SnippetsWrite, op.asker)?;
                self.perform(&permit, op.asker, || {
                    snippets.save(SnippetDraft { keyword, name, text }, replaces.as_deref())
                })
            }
            "delete" => {
                let Keyword { keyword } = op.decode()?;
                bounded(&keyword, "keyword", MAX_FIELD_BYTES)?;
                let permit = self.permit(&Request::SnippetsWrite, op.asker)?;
                let deleted = self.perform(&permit, op.asker, || snippets.delete(&keyword))?;
                Ok(json!({ "deleted": deleted }))
            }
            _ => Err(op.unknown()),
        }
    }
}
