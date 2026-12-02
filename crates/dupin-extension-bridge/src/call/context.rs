use dupin_broker::{ContextAccess, Request};
use serde_json::{Value, json};

use super::{Nothing, Op};
use crate::Session;
use crate::services::Failure;

impl Session {
    pub(super) fn context(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let context = &self.bridge.services.context;
        match op.method {
            "frontmost" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Context(ContextAccess::Frontmost), op.asker)?;
                let app = context.frontmost()?;
                self.release(&permit, op.asker)?;
                Ok(json!({ "app": app }))
            }
            "document" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Context(ContextAccess::Document), op.asker)?;
                let document = context.document()?;
                self.release(&permit, op.asker)?;
                Ok(json!({ "document": document }))
            }
            _ => Err(op.unknown()),
        }
    }
}
