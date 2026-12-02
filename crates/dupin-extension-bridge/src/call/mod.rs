mod apps;
mod audio;
mod authority;
mod bluetooth;
mod calendar;
mod clipboard;
mod contacts;
mod context;
mod exec;
mod files;
mod http;
mod lookup;
mod reminders;
mod snippets;
mod storage;
mod windows;

use std::time::Instant;

use dupin_broker::ScopeName;
use serde::Deserialize;
use serde_json::Value;

use crate::services::Failure;
use crate::{Asker, Session};

pub(crate) use exec::placeholder;

struct Op<'a> {
    name: &'a str,
    method: &'a str,
    args: &'a [u8],
    deadline: Instant,
    asker: Asker<'a>,
}

impl<'a> Op<'a> {
    fn decode<T: Deserialize<'a>>(&self) -> Result<T, Failure> {
        decode(self.args)
    }

    fn unknown(&self) -> Failure {
        Failure::new(
            "unknown-operation",
            format!(
                "`{}` isn't a host service",
                self.name.chars().take(64).collect::<String>()
            ),
        )
    }
}

impl Session {
    pub(crate) fn dispatch(
        &self,
        op: &str,
        args: &[u8],
        deadline: Instant,
        asker: Asker<'_>,
    ) -> Result<Value, Failure> {
        let (service, method) = op.split_once('.').unwrap_or((op, ""));
        let op = Op {
            name: op,
            method,
            args,
            deadline,
            asker,
        };
        match service {
            "http" => self.http(&op),
            "files" => self.files(&op),
            "exec" => self.exec(&op),
            "storage" => self.storage(&op),
            "clipboard" => self.clipboard(&op),
            "dictionary" => self.dictionary(&op),
            "calculator" => self.calculator(&op),
            "snippets" => self.snippets(&op),
            "calendar" => self.calendar(&op),
            "contacts" => self.contacts(&op),
            "reminders" => self.reminders(&op),
            "windows" => self.windows(&op),
            "apps" => self.apps(&op),
            "audio" => self.audio(&op),
            "bluetooth" => self.bluetooth(&op),
            "context" => self.context(&op),
            _ => Err(op.unknown()),
        }
    }
}

fn decode<'a, T: Deserialize<'a>>(args: &'a [u8]) -> Result<T, Failure> {
    serde_json::from_slice(args).map_err(|error| Failure::invalid(format!("invalid arguments: {error}")))
}

fn bounded(text: &str, name: &str, max: usize) -> Result<(), Failure> {
    if text.len() > max {
        return Err(Failure::invalid(format!("`{name}` is longer than {max} bytes")));
    }
    Ok(())
}

fn scope_name(name: &str) -> Result<ScopeName, Failure> {
    ScopeName::new(name).map_err(|error| Failure::invalid(format!("`{name}`: {error}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}
