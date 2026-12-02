use std::time::Instant;

use dupin_broker::{BluetoothAccess, Request};
use dupin_host_services::bluetooth::Address;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Nothing, Op};
use crate::Session;
use crate::services::Failure;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceArgs {
    address: String,
}

impl Session {
    pub(super) fn bluetooth(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let bluetooth = &self.bridge.services.bluetooth;
        match op.method {
            "devices" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Bluetooth(BluetoothAccess::Read), op.asker)?;
                let devices = bluetooth.devices()?;
                self.release(&permit, op.asker)?;
                Ok(json!({ "devices": devices }))
            }
            method @ ("connect" | "disconnect") => {
                let DeviceArgs { address } = op.decode()?;
                let address = Address::parse(&address)?;
                let permit = self.permit(&Request::Bluetooth(BluetoothAccess::Connect), op.asker)?;
                let mut proceed = || {
                    self.perform(&permit, op.asker, || {
                        if Instant::now() >= op.deadline {
                            return Err(Failure::new(
                                "timeout",
                                "the call has no time left to connect or disconnect",
                            ));
                        }
                        Ok(())
                    })
                };
                let outcome = bluetooth.set_connected(&address, method == "connect", &mut proceed)?;
                self.release(&permit, op.asker)?;
                Ok(json!({ "outcome": outcome }))
            }
            _ => Err(op.unknown()),
        }
    }
}
