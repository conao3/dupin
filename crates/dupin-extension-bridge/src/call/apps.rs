use dupin_broker::{AppsAccess, Request};
use dupin_host_services::apps::Target;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Nothing, Op, bounded};
use crate::Session;
use crate::services::Failure;

const MAX_APP_PATH_BYTES: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppArgs {
    pid: Option<u32>,
    path: Option<String>,
}

impl AppArgs {
    fn target(self) -> Result<Target, Failure> {
        match (self.pid, self.path) {
            (Some(pid), None) => Ok(Target::Pid(pid)),
            (None, Some(path)) => {
                bounded(&path, "path", MAX_APP_PATH_BYTES)?;
                if !path.starts_with('/') {
                    return Err(Failure::invalid("`path` must be absolute"));
                }
                Ok(Target::Path(path))
            }
            _ => Err(Failure::invalid(
                "name the app by exactly one of `pid` and `path`",
            )),
        }
    }
}

impl Session {
    pub(super) fn apps(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let apps = &self.bridge.services.apps;
        match op.method {
            "running" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Apps(AppsAccess::Read), op.asker)?;
                let running = apps.running()?;
                self.release(&permit, op.asker)?;
                Ok(json!({ "apps": running }))
            }
            method @ ("hide" | "quit" | "forceQuit") => {
                let target = op.decode::<AppArgs>()?.target()?;
                let permit = self.permit(&Request::Apps(AppsAccess::Control), op.asker)?;
                let outcome = self.effect(&permit, op.asker, |authority| match method {
                    "hide" => apps.hide(&target, authority),
                    _ => apps.quit(&target, method == "forceQuit", authority),
                })?;
                Ok(json!({ "outcome": outcome }))
            }
            _ => Err(op.unknown()),
        }
    }
}
