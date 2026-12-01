//! The `audio` capability: the Mac's sound outputs and inputs, which of them is the default,
//! an output's volume and mute, and changing those.
//!
//! A device is named by its CoreAudio UID, which stays the same across launches and
//! reconnections, where its numeric object ID doesn't. Only devices that can be the default
//! for their direction are listed, never hidden ones, and a request reaches only a device the
//! list holds for the direction it names, so a package can't change anything else. None of it
//! needs macOS access.

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::service::{Authority, ServiceError, bounded, one_line};

/// The most devices listed in each direction.
pub const MAX_DEVICES: usize = 64;
pub const MAX_NAME_BYTES: usize = 256;
/// The longest device ID a request may name or a listing holds.
pub const MAX_ID_BYTES: usize = 256;

/// Which way sound goes through a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Output,
    Input,
}

impl Direction {
    fn noun(self) -> &'static str {
        match self {
            Self::Output => "output",
            Self::Input => "input",
        }
    }
}

/// How a device connects to the Mac, as CoreAudio reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[serde(rename = "built-in")]
    BuiltIn,
    Bluetooth,
    Usb,
    AirPlay,
    Hdmi,
    DisplayPort,
    Thunderbolt,
    FireWire,
    Pci,
    Virtual,
    Aggregate,
    /// An iPhone's microphone through Continuity.
    Continuity,
    #[default]
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Device {
    /// Its CoreAudio UID.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub transport: Transport,
    /// The default device for its direction.
    #[serde(default)]
    pub default: bool,
    /// An output's volume from 0 to 1, or none for an input or an output without a volume
    /// Dupin can set.
    #[serde(default)]
    pub volume: Option<f64>,
    /// Whether an output is muted, or none for an input or an output that can't be muted.
    #[serde(default)]
    pub muted: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Devices {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
}

impl Devices {
    fn of(&self, direction: Direction) -> &[Device] {
        match direction {
            Direction::Output => &self.outputs,
            Direction::Input => &self.inputs,
        }
    }

    fn of_mut(&mut self, direction: Direction) -> &mut Vec<Device> {
        match direction {
            Direction::Output => &mut self.outputs,
            Direction::Input => &mut self.inputs,
        }
    }
}

/// Where the devices come from: CoreAudio in `dupin-mac`, [`Fixture`] in tests.
pub trait Audio: Send + Sync {
    /// Every device that can be the default output or input, each flagged if it is.
    fn devices(&self) -> Result<Devices, ServiceError>;
    /// Makes the device with this UID the default for `direction`. Each change checks
    /// `authority` once it has found the device, just before it changes it, and answers
    /// [`ServiceError::NotFound`] for a device that went away and
    /// [`ServiceError::Unsupported`] for one without the control.
    fn set_default(
        &self,
        direction: Direction,
        id: &str,
        authority: Authority<'_>,
    ) -> Result<(), ServiceError>;
    /// Sets the output with this UID to `volume`, from 0 to 1.
    fn set_volume(&self, id: &str, volume: f64, authority: Authority<'_>) -> Result<(), ServiceError>;
    fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<(), ServiceError>;
}

pub struct Service<A> {
    backend: A,
}

impl<A: Audio> Service<A> {
    pub fn new(backend: A) -> Self {
        Self { backend }
    }

    /// The outputs, then the inputs, each with at most one default.
    pub fn devices(&self) -> Result<Devices, ServiceError> {
        let Devices { outputs, inputs } = self.backend.devices()?;
        Ok(Devices {
            outputs: listed(outputs, Direction::Output),
            inputs: listed(inputs, Direction::Input),
        })
    }

    /// Makes the listed device the default for `direction`, and returns it as it is now.
    pub fn set_default(
        &self,
        direction: Direction,
        id: &str,
        authority: Authority<'_>,
    ) -> Result<Device, ServiceError> {
        let device = self.find(direction, id)?;
        self.backend.set_default(direction, &device.id, authority)?;
        self.now(direction, &device.id)
    }

    /// Sets a listed output's volume, from 0 to 1, and returns it as it is now.
    pub fn set_volume(
        &self,
        id: &str,
        volume: f64,
        authority: Authority<'_>,
    ) -> Result<Device, ServiceError> {
        if !(0.0..=1.0).contains(&volume) {
            return Err(ServiceError::Invalid("a volume is from 0 to 1".into()));
        }
        // The backend tells a device without the control from one unplugged since the listing,
        // which the listing can't.
        let device = self.find(Direction::Output, id)?;
        self.backend.set_volume(&device.id, volume, authority)?;
        self.now(Direction::Output, &device.id)
    }

    /// Mutes or unmutes a listed output, and returns it as it is now.
    pub fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<Device, ServiceError> {
        let device = self.find(Direction::Output, id)?;
        self.backend.set_muted(&device.id, muted, authority)?;
        self.now(Direction::Output, &device.id)
    }

    fn find(&self, direction: Direction, id: &str) -> Result<Device, ServiceError> {
        if !valid_id(id) {
            return Err(ServiceError::Invalid(format!(
                "a device ID is 1 to {MAX_ID_BYTES} bytes without control characters"
            )));
        }
        self.devices()?
            .of(direction)
            .iter()
            .find(|device| device.id == id)
            .cloned()
            .ok_or_else(|| ServiceError::NotFound(format!("no {} device has that ID", direction.noun())))
    }

    /// The device after a change, read again, since macOS may round a volume or refuse it.
    fn now(&self, direction: Direction, id: &str) -> Result<Device, ServiceError> {
        self.find(direction, id).map_err(|error| match error {
            ServiceError::NotFound(_) => {
                ServiceError::NotFound(format!("the {} device went away", direction.noun()))
            }
            error => error,
        })
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_BYTES && !id.chars().any(char::is_control)
}

/// The devices a guest may see: valid and distinct IDs, bounded names, one default at most,
/// and a volume and mute only for outputs, the volume within 0 to 1.
fn listed(devices: Vec<Device>, direction: Direction) -> Vec<Device> {
    let mut listed: Vec<Device> = Vec::new();
    for device in devices {
        if listed.len() == MAX_DEVICES {
            break;
        }
        if !valid_id(&device.id) || listed.iter().any(|seen| seen.id == device.id) {
            continue;
        }
        let name = match bounded(one_line(&device.name), MAX_NAME_BYTES) {
            name if name.is_empty() => device.id.clone(),
            name => name,
        };
        let output = direction == Direction::Output;
        listed.push(Device {
            name,
            default: device.default && !listed.iter().any(|seen| seen.default),
            volume: device
                .volume
                .filter(|volume| output && volume.is_finite())
                .map(|volume| volume.clamp(0.0, 1.0)),
            muted: device.muted.filter(|_| output),
            ..device
        });
    }
    listed
}

/// Fixed devices that the requests change in place: choosing a default moves the flag to it,
/// and an output's volume and mute take the value set, the volume rounded to the nearest of
/// `volume_steps` steps when the fixture has them, as many devices round it.
#[derive(Debug, Default)]
pub struct Fixture {
    devices: Mutex<Devices>,
    volume_steps: Option<u32>,
}

impl Fixture {
    pub fn new(devices: Devices) -> Self {
        Self {
            devices: Mutex::new(devices),
            volume_steps: None,
        }
    }

    /// Rounds every volume set to the nearest of `steps` steps from 0 to 1.
    pub fn with_volume_steps(self, steps: u32) -> Self {
        Self {
            volume_steps: Some(steps.max(1)),
            ..self
        }
    }

    fn devices_mut(&self) -> MutexGuard<'_, Devices> {
        self.devices.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the output with this ID, refusing as `unsupported` one without the control,
    /// whose value the fixture gives as `null`.
    fn output(
        &self,
        id: &str,
        authority: Authority<'_>,
        has_control: impl Fn(&Device) -> bool,
        unsupported: &str,
        change: impl FnOnce(&mut Device),
    ) -> Result<(), ServiceError> {
        let mut devices = self.devices_mut();
        let device = devices
            .outputs
            .iter_mut()
            .find(|device| device.id == id)
            .ok_or_else(|| ServiceError::NotFound("no output device has that ID".into()))?;
        if !has_control(device) {
            return Err(ServiceError::Unsupported(unsupported.into()));
        }
        authority.check()?;
        change(device);
        Ok(())
    }
}

impl Audio for Fixture {
    fn devices(&self) -> Result<Devices, ServiceError> {
        Ok(self.devices_mut().clone())
    }

    fn set_default(
        &self,
        direction: Direction,
        id: &str,
        authority: Authority<'_>,
    ) -> Result<(), ServiceError> {
        let mut devices = self.devices_mut();
        let devices = devices.of_mut(direction);
        if !devices.iter().any(|device| device.id == id) {
            return Err(ServiceError::NotFound(format!(
                "no {} device has that ID",
                direction.noun()
            )));
        }
        authority.check()?;
        for device in devices {
            device.default = device.id == id;
        }
        Ok(())
    }

    fn set_volume(&self, id: &str, volume: f64, authority: Authority<'_>) -> Result<(), ServiceError> {
        let volume = match self.volume_steps.map(f64::from) {
            Some(steps) => (volume * steps).round() / steps,
            None => volume,
        };
        self.output(
            id,
            authority,
            |device| device.volume.is_some(),
            "the device has no volume Dupin can set",
            |device| device.volume = Some(volume),
        )
    }

    fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<(), ServiceError> {
        self.output(
            id,
            authority,
            |device| device.muted.is_some(),
            "the device can't be muted",
            |device| device.muted = Some(muted),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, transport: Transport) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            transport,
            default: false,
            volume: None,
            muted: None,
        }
    }

    fn output(id: &str, name: &str, transport: Transport, volume: f64) -> Device {
        Device {
            volume: Some(volume),
            muted: Some(false),
            ..device(id, name, transport)
        }
    }

    fn service() -> Service<Fixture> {
        let speakers = Device {
            default: true,
            ..output(
                "BuiltInSpeakerDevice",
                "MacBook Pro Speakers",
                Transport::BuiltIn,
                0.5,
            )
        };
        let microphone = Device {
            default: true,
            ..device(
                "BuiltInMicrophoneDevice",
                "MacBook Pro Microphone",
                Transport::BuiltIn,
            )
        };
        Service::new(Fixture::new(Devices {
            outputs: vec![
                speakers,
                output("AA-BB:output", "AirPods Pro", Transport::Bluetooth, 0.25),
                device("HDMI-1", "LG UltraFine", Transport::Hdmi),
            ],
            inputs: vec![
                microphone,
                device("AA-BB:input", "AirPods Pro", Transport::Bluetooth),
            ],
        }))
    }

    #[test]
    fn choosing_a_default_moves_it_and_returns_the_device_as_it_is_now() {
        let service = service();
        let chosen = service
            .set_default(Direction::Output, "AA-BB:output", Authority::granted())
            .unwrap();
        assert!(chosen.default);
        let outputs = service.devices().unwrap().outputs;
        let defaults: Vec<_> = outputs.iter().filter(|device| device.default).collect();
        assert_eq!(defaults, [&chosen]);
        assert!(
            service
                .set_default(Direction::Input, "AA-BB:input", Authority::granted())
                .unwrap()
                .default
        );
        assert!(
            service.devices().unwrap().outputs[1].default,
            "inputs are their own"
        );
    }

    #[test]
    fn a_request_reaches_only_a_device_listed_for_its_direction() {
        let service = service();
        for (direction, id) in [
            (Direction::Output, "AA-BB:input"),
            (Direction::Input, "AA-BB:output"),
            (Direction::Output, "Unplugged"),
        ] {
            let error = service
                .set_default(direction, id, Authority::granted())
                .unwrap_err();
            assert_eq!(error.code(), "not-found", "{direction:?} {id}");
        }
        assert_eq!(
            service
                .set_volume("AA-BB:input", 0.5, Authority::granted())
                .unwrap_err()
                .code(),
            "not-found",
            "an input has no volume to set"
        );
        assert_eq!(
            service
                .set_muted("Unplugged", true, Authority::granted())
                .unwrap_err()
                .code(),
            "not-found"
        );
        for id in ["", "a\nb", &"x".repeat(MAX_ID_BYTES + 1)] {
            assert_eq!(
                service
                    .set_default(Direction::Output, id, Authority::granted())
                    .unwrap_err()
                    .code(),
                "invalid",
                "{id:?}"
            );
        }
    }

    #[test]
    fn volume_is_from_0_to_1_and_only_for_an_output_that_has_one() {
        let service = service();
        let changed = service
            .set_volume("AA-BB:output", 0.75, Authority::granted())
            .unwrap();
        assert_eq!(changed.volume, Some(0.75));
        for volume in [-0.1, 1.01, f64::NAN, f64::INFINITY] {
            assert_eq!(
                service
                    .set_volume("AA-BB:output", volume, Authority::granted())
                    .unwrap_err()
                    .code(),
                "invalid",
                "{volume}"
            );
        }
        assert_eq!(
            service
                .set_volume("HDMI-1", 0.5, Authority::granted())
                .unwrap_err()
                .code(),
            "unsupported"
        );
        assert_eq!(
            service
                .set_muted("HDMI-1", true, Authority::granted())
                .unwrap_err()
                .code(),
            "unsupported"
        );
        let muted = service
            .set_muted("BuiltInSpeakerDevice", true, Authority::granted())
            .unwrap();
        assert_eq!((muted.muted, muted.volume), (Some(true), Some(0.5)));
    }

    #[test]
    fn a_listing_holds_valid_distinct_devices_with_one_default_and_bounded_values() {
        let mut long = output("long", &"n".repeat(MAX_NAME_BYTES + 3), Transport::Usb, 1.5);
        long.default = true;
        let mut second = output("second", "  ", Transport::Usb, f64::NAN);
        second.default = true;
        let mut input = output("mic", "Mic", Transport::Usb, 0.5);
        input.default = true;
        let mut outputs = vec![
            output("", "Empty", Transport::Usb, 0.5),
            output("a\tb", "Control", Transport::Usb, 0.5),
            long,
            output("long", "Duplicate", Transport::Usb, 0.5),
            second,
        ];
        outputs.extend((0..MAX_DEVICES).map(|n| output(&format!("d{n}"), "D", Transport::Usb, 0.5)));
        let listed = Service::new(Fixture::new(Devices {
            outputs,
            inputs: vec![input],
        }))
        .devices()
        .unwrap();
        assert_eq!(listed.outputs.len(), MAX_DEVICES);
        let [long, second] = &listed.outputs[..2] else {
            unreachable!()
        };
        assert_eq!(
            (long.id.as_str(), long.name.len(), long.volume, long.default),
            ("long", MAX_NAME_BYTES, Some(1.0), true)
        );
        assert_eq!(
            (second.name.as_str(), second.volume, second.default),
            ("second", None, false),
            "a blank name shows the ID, and only the first default counts"
        );
        let mic = &listed.inputs[0];
        assert_eq!((mic.volume, mic.muted, mic.default), (None, None, true));
    }

    #[test]
    fn a_name_shows_on_one_line() {
        let mut device = output("studio", "Studio\nSpeakers\t (2)\u{7}", Transport::Usb, 0.5);
        device.default = true;
        let listed = Service::new(Fixture::new(Devices {
            outputs: vec![device],
            inputs: Vec::new(),
        }))
        .devices()
        .unwrap();
        assert_eq!(listed.outputs[0].name, "Studio Speakers (2)");
    }

    #[test]
    fn authority_withdrawn_once_the_device_is_found_changes_nothing() {
        let service = service();
        let withdrawn = || Err(ServiceError::Withdrawn);
        let authority = Authority::new(&withdrawn);
        for error in [
            service.set_default(Direction::Output, "AA-BB:output", authority),
            service.set_volume("AA-BB:output", 0.9, authority),
            service.set_muted("AA-BB:output", true, authority),
        ] {
            assert_eq!(error.unwrap_err(), ServiceError::Withdrawn);
        }
        assert_eq!(
            service.devices().unwrap().outputs[1],
            output("AA-BB:output", "AirPods Pro", Transport::Bluetooth, 0.25)
        );
        assert_eq!(
            service
                .set_volume("Unplugged", 0.5, authority)
                .unwrap_err()
                .code(),
            "not-found",
            "a device that isn't there is looked up before authority is asked"
        );
    }

    #[test]
    fn a_device_that_rounds_the_volume_reports_what_it_took() {
        let service = Service::new(
            Fixture::new(Devices {
                outputs: vec![output("usb", "USB", Transport::Usb, 0.1875)],
                inputs: Vec::new(),
            })
            .with_volume_steps(16),
        );
        let taken = service.set_volume("usb", 0.2, Authority::granted()).unwrap();
        assert_eq!(taken.volume, Some(0.1875));
    }

    #[test]
    fn devices_reach_a_guest_in_its_shape() {
        let json = serde_json::to_value(service().devices().unwrap()).unwrap();
        assert_eq!(
            json["outputs"][0],
            serde_json::json!({
                "id": "BuiltInSpeakerDevice",
                "name": "MacBook Pro Speakers",
                "transport": "built-in",
                "default": true,
                "volume": 0.5,
                "muted": false,
            })
        );
        assert_eq!(json["inputs"][1]["transport"], "bluetooth");
        assert_eq!(json["inputs"][1]["volume"], serde_json::Value::Null);
        assert_eq!(serde_json::to_value(Transport::AirPlay).unwrap(), "airplay");
    }
}
