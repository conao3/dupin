use dupin_broker::{Request, WindowsAccess};
use dupin_host_services::windows::Frame;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Nothing, Op};
use crate::Session;
use crate::services::Failure;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameArgs {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Session {
    pub(super) fn windows(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let windows = &self.bridge.services.windows;
        match op.method {
            "displays" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Windows(WindowsAccess::Read), op.asker)?;
                let displays = windows.displays()?;
                self.release(&permit, op.asker)?;
                Ok(json!({ "displays": displays }))
            }
            "focused" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Windows(WindowsAccess::Read), op.asker)?;
                let window = windows.focused()?;
                self.release(&permit, op.asker)?;
                Ok(json!({ "window": window }))
            }
            "setFrame" => {
                let FrameArgs { x, y, width, height } = op.decode()?;
                let permit = self.permit(&Request::Windows(WindowsAccess::Arrange), op.asker)?;
                let frame = self.effect(&permit, op.asker, |authority| {
                    windows.set_frame(Frame::new(x, y, width, height), authority)
                })?;
                Ok(json!({ "frame": frame }))
            }
            _ => Err(op.unknown()),
        }
    }
}
