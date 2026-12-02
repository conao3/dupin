use dupin_broker::{AudioAccess, Request};
use dupin_host_services::audio::{Direction, MAX_ID_BYTES};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Nothing, Op, bounded};
use crate::Session;
use crate::services::Failure;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultArgs {
    direction: Direction,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VolumeArgs {
    id: String,
    volume: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MutedArgs {
    id: String,
    muted: bool,
}

enum Change {
    Default(Direction),
    Volume(f64),
    Muted(bool),
}

impl Session {
    pub(super) fn audio(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let audio = &self.bridge.services.audio;
        let (id, change) = match op.method {
            "devices" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Audio(AudioAccess::Read), op.asker)?;
                let devices = audio.devices()?;
                self.release(&permit, op.asker)?;
                return Ok(devices);
            }
            "setDefault" => {
                let DefaultArgs { direction, id } = op.decode()?;
                (id, Change::Default(direction))
            }
            "setVolume" => {
                let VolumeArgs { id, volume } = op.decode()?;
                (id, Change::Volume(volume))
            }
            "setMuted" => {
                let MutedArgs { id, muted } = op.decode()?;
                (id, Change::Muted(muted))
            }
            _ => return Err(op.unknown()),
        };
        bounded(&id, "id", MAX_ID_BYTES)?;
        let permit = self.permit(&Request::Audio(AudioAccess::Control), op.asker)?;
        let device = self.effect(&permit, op.asker, |authority| match change {
            Change::Default(direction) => audio.set_default(direction, &id, authority),
            Change::Volume(volume) => audio.set_volume(&id, volume, authority),
            Change::Muted(muted) => audio.set_muted(&id, muted, authority),
        })?;
        Ok(json!({ "device": device }))
    }
}
