//! The `bluetooth` capability: the Mac's paired Bluetooth devices, and connecting or
//! disconnecting one of them.
//!
//! Both need macOS Bluetooth access. The service only reads its status, which never prompts:
//! while macOS hasn't been asked, a call fails with [`ServiceError::NeedsPermission`], and only
//! the app asks, from a deliberate action such as Request Access. A request reaches only a
//! device the paired list holds, so a package can't pair or reach anything else.

use std::fmt;
use std::sync::{Mutex, PoisonError};

use dupin_broker::{OsAccess, OsPermission};
use serde::{Deserialize, Serialize};

use crate::service::{ServiceError, bounded};

const MAX_NAME_BYTES: usize = 256;
const MAX_DEVICES: usize = 256;

pub const PERMISSION: OsPermission = OsPermission::Bluetooth;

/// A device address in its canonical form, `AA:BB:CC:DD:EE:FF`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Address(String);

impl Address {
    /// Six hex octets separated by `:` or `-`, in either case.
    pub fn parse(text: &str) -> Result<Self, ServiceError> {
        let invalid = || {
            ServiceError::Invalid(
                "a Bluetooth address is six hex octets separated by `:` or `-`, such as \
                 `AA:BB:CC:DD:EE:FF`"
                    .into(),
            )
        };
        if text.len() != 17 {
            return Err(invalid());
        }
        let octets: Vec<&str> = text.split([':', '-']).collect();
        if octets.len() != 6
            || !octets
                .iter()
                .all(|octet| octet.len() == 2 && octet.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(invalid());
        }
        Ok(Self(octets.join(":").to_ascii_uppercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Address {
    type Error = String;
    fn try_from(value: String) -> Result<Self, String> {
        Self::parse(&value).map_err(|error| error.to_string())
    }
}

impl From<Address> for String {
    fn from(value: Address) -> String {
        value.0
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a device is, from its Bluetooth class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Computer,
    Phone,
    Headphones,
    Speaker,
    /// Audio or video of another sort, such as a hands-free kit or a car's stereo.
    Audio,
    Keyboard,
    Mouse,
    Trackpad,
    Gamepad,
    Wearable,
    /// An input device of another sort, such as a remote or a pen.
    Peripheral,
    #[default]
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// The device's name, or its address when it has none.
    pub name: String,
    pub address: Address,
    pub connected: bool,
    #[serde(default)]
    pub kind: Kind,
}

/// What connecting or disconnecting did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// The device as it is after the attempt.
    pub device: Device,
    /// Whether it ended connected, or disconnected, as asked.
    pub done: bool,
}

/// Where the devices come from: IOBluetooth in `dupin-mac`, [`Fixture`] in tests.
pub trait Bluetooth: Send + Sync {
    /// macOS's answer for Bluetooth access, read without prompting.
    fn access(&self) -> OsAccess;
    /// The paired devices.
    fn paired(&self) -> Vec<Device>;
    /// Connects the paired device at `address`, or with `connect` false disconnects it. `proceed`
    /// is asked immediately before the device is changed, and only when it would change; `false`
    /// leaves it as it was. The backend waits for `proceed`, so it must not call back into it.
    fn set_connected(&self, address: &Address, connect: bool, proceed: &mut dyn FnMut() -> bool);
}

pub struct Service<B> {
    backend: B,
    /// Held by one connect or disconnect at a time, from its last check until its outcome is
    /// read, so a request waiting behind another is checked only once its turn comes.
    turn: Mutex<()>,
}

impl<B: Bluetooth> Service<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            turn: Mutex::new(()),
        }
    }

    pub fn devices(&self) -> Result<Vec<Device>, ServiceError> {
        self.allowed()?;
        Ok(self.listed())
    }

    /// Connects the paired device at `address`, or with `connect` false disconnects it; none
    /// when no paired device has that address, before or after the attempt. `proceed` is asked
    /// just before the device is changed, and its error leaves the device as it was; it must not
    /// call back into this service, which waits for it.
    pub fn set_connected<E: From<ServiceError>>(
        &self,
        address: &Address,
        connect: bool,
        proceed: impl FnOnce() -> Result<(), E>,
    ) -> Result<Option<Outcome>, E> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        self.allowed()?;
        if self.find(address).is_none() {
            return Ok(None);
        }
        let mut proceed = Some(proceed);
        let mut stopped = None;
        self.backend.set_connected(
            address,
            connect,
            &mut || match proceed.take().map(|proceed| proceed()) {
                Some(Ok(())) => true,
                Some(Err(error)) => {
                    stopped = Some(error);
                    false
                }
                None => false,
            },
        );
        if let Some(error) = stopped {
            return Err(error);
        }
        let Some(device) = self.find(address) else {
            return Ok(None);
        };
        let done = device.connected == connect;
        Ok(Some(Outcome { device, done }))
    }

    fn listed(&self) -> Vec<Device> {
        let mut devices: Vec<Device> = self
            .backend
            .paired()
            .into_iter()
            .map(|device| {
                let name = bounded(
                    device
                        .name
                        .chars()
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .collect::<String>()
                        .trim()
                        .to_owned(),
                    MAX_NAME_BYTES,
                );
                Device {
                    name: if name.is_empty() {
                        device.address.to_string()
                    } else {
                        name
                    },
                    ..device
                }
            })
            .collect();
        devices.truncate(MAX_DEVICES);
        devices
    }

    fn find(&self, address: &Address) -> Option<Device> {
        self.listed()
            .into_iter()
            .find(|device| &device.address == address)
    }

    fn allowed(&self) -> Result<(), ServiceError> {
        match ServiceError::from_access(PERMISSION, self.backend.access()) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// A fixed list of paired devices: connecting one marks it connected and disconnecting marks
/// it disconnected, unless its address is among `refuse`, which stay as they were, or among
/// `unpair`, which are unpaired by the attempt.
#[derive(Debug)]
pub struct Fixture {
    pub access: OsAccess,
    pub unpair: Vec<Address>,
    devices: std::sync::Mutex<Vec<Device>>,
    refuse: Vec<Address>,
}

impl Fixture {
    pub fn new(devices: Vec<Device>, refuse: Vec<Address>) -> Self {
        Self {
            access: OsAccess::Allowed,
            unpair: Vec::new(),
            devices: std::sync::Mutex::new(devices),
            refuse,
        }
    }

    fn devices(&self) -> std::sync::MutexGuard<'_, Vec<Device>> {
        self.devices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Bluetooth for Fixture {
    fn access(&self) -> OsAccess {
        self.access
    }

    fn paired(&self) -> Vec<Device> {
        self.devices().clone()
    }

    fn set_connected(&self, address: &Address, connect: bool, proceed: &mut dyn FnMut() -> bool) {
        let unchanged = self
            .devices()
            .iter()
            .any(|device| &device.address == address && device.connected == connect);
        if unchanged || !proceed() {
            return;
        }
        if self.unpair.contains(address) {
            self.devices().retain(|device| &device.address != address);
            return;
        }
        if self.refuse.contains(address) {
            return;
        }
        if let Some(device) = self
            .devices()
            .iter_mut()
            .find(|device| &device.address == address)
        {
            device.connected = connect;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> Address {
        Address::parse(text).unwrap()
    }

    fn go() -> Result<(), ServiceError> {
        Ok(())
    }

    fn device(name: &str, text: &str, connected: bool) -> Device {
        Device {
            name: name.into(),
            address: address(text),
            connected,
            kind: Kind::Headphones,
        }
    }

    fn service(refuse: Vec<Address>) -> Service<Fixture> {
        Service::new(Fixture::new(
            vec![
                device("Headphones", "AA:BB:CC:DD:EE:01", false),
                device("Keyboard", "AA:BB:CC:DD:EE:02", true),
            ],
            refuse,
        ))
    }

    #[test]
    fn an_address_is_six_hex_octets_and_is_written_upper_case_with_colons() {
        assert_eq!(address("aa-bb-cc-dd-ee-0f").as_str(), "AA:BB:CC:DD:EE:0F");
        assert_eq!(address("AA:bb:CC:dd:EE:ff").as_str(), "AA:BB:CC:DD:EE:FF");
        for bad in [
            "",
            "AA:BB:CC:DD:EE",
            "AA:BB:CC:DD:EE:FF:00",
            "AABBCCDDEEFF",
            "AA:BB:CC:DD:EE:GG",
            "AA BB CC DD EE FF",
            "A:BB:CC:DD:EE:FFF",
            "ＡA:BB:CC:DD:EE:F",
        ] {
            assert!(
                matches!(Address::parse(bad), Err(ServiceError::Invalid(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_request_reaches_only_a_paired_device_and_reports_it_as_it_ended() {
        let service = service(Vec::new());
        assert_eq!(
            service.set_connected(&address("AA:BB:CC:DD:EE:99"), true, go),
            Ok(None),
            "an unpaired address"
        );
        let connected = service
            .set_connected(&address("aa:bb:cc:dd:ee:01"), true, go)
            .unwrap()
            .unwrap();
        assert_eq!((connected.device.connected, connected.done), (true, true));
        let disconnected = service
            .set_connected(&address("AA:BB:CC:DD:EE:02"), false, go)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                disconnected.device.name.as_str(),
                disconnected.device.connected,
                disconnected.done
            ),
            ("Keyboard", false, true)
        );
        assert!(
            service
                .devices()
                .unwrap()
                .iter()
                .all(|device| device.connected == (device.address == address("AA:BB:CC:DD:EE:01")))
        );
    }

    #[test]
    fn a_request_waiting_for_its_turn_is_checked_when_its_turn_comes() {
        let service = std::sync::Arc::new(service(Vec::new()));
        let headphones = || address("AA:BB:CC:DD:EE:01");
        let (entered, holding) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let first = {
            let service = service.clone();
            std::thread::spawn(move || {
                service.set_connected(&headphones(), true, || {
                    entered.send(()).unwrap();
                    let _ = held.recv();
                    go()
                })
            })
        };
        holding.recv().unwrap();
        let second = {
            let service = service.clone();
            std::thread::spawn(move || {
                service.set_connected(&headphones(), false, || {
                    assert!(
                        service.backend.paired()[0].connected,
                        "the first request's outcome is read before this one is checked"
                    );
                    Err(ServiceError::Failed("revoked".into()))
                })
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        release.send(()).unwrap();
        let connected = first.join().unwrap().unwrap().unwrap();
        assert_eq!((connected.device.connected, connected.done), (true, true));
        assert_eq!(
            second.join().unwrap(),
            Err(ServiceError::Failed("revoked".into()))
        );
        assert!(
            service.backend.paired()[0].connected,
            "the refused request changed nothing"
        );
    }

    #[test]
    fn a_device_that_refuses_stays_as_it_was_and_isnt_done() {
        let service = service(vec![address("AA:BB:CC:DD:EE:01")]);
        let refused = service
            .set_connected(&address("AA:BB:CC:DD:EE:01"), true, go)
            .unwrap()
            .unwrap();
        assert_eq!((refused.device.connected, refused.done), (false, false));
    }

    #[test]
    fn a_device_unpaired_during_the_attempt_is_reported_as_no_paired_device() {
        let mut fixture = Fixture::new(vec![device("Headphones", "AA:BB:CC:DD:EE:01", false)], Vec::new());
        fixture.unpair = vec![address("AA:BB:CC:DD:EE:01")];
        let service = Service::new(fixture);
        assert_eq!(
            service.set_connected(&address("AA:BB:CC:DD:EE:01"), true, go),
            Ok(None)
        );
        assert_eq!(service.devices(), Ok(Vec::new()));
    }

    #[test]
    fn nothing_is_read_or_changed_without_bluetooth_access() {
        for (access, error) in [
            (OsAccess::NotDetermined, ServiceError::NeedsPermission(PERMISSION)),
            (OsAccess::Denied, ServiceError::PermissionDenied(PERMISSION)),
            (
                OsAccess::Restricted,
                ServiceError::PermissionRestricted(PERMISSION),
            ),
        ] {
            let mut fixture =
                Fixture::new(vec![device("Headphones", "AA:BB:CC:DD:EE:01", false)], Vec::new());
            fixture.access = access;
            let service = Service::new(fixture);
            assert_eq!(service.devices(), Err(error.clone()));
            assert_eq!(
                service.set_connected(&address("AA:BB:CC:DD:EE:01"), true, go),
                Err(error)
            );
            assert!(!service.backend.paired()[0].connected);
        }
    }

    #[test]
    fn names_are_one_bounded_line_and_a_device_without_one_is_named_by_its_address() {
        let listed = Service::new(Fixture::new(
            vec![
                device(&"x".repeat(MAX_NAME_BYTES + 5), "AA:BB:CC:DD:EE:01", false),
                device(" \n ", "AA:BB:CC:DD:EE:02", false),
                device("Desk\nSpeaker", "AA:BB:CC:DD:EE:03", false),
            ],
            Vec::new(),
        ))
        .devices()
        .unwrap();
        let names: Vec<_> = listed.iter().map(|device| device.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "x".repeat(MAX_NAME_BYTES).as_str(),
                "AA:BB:CC:DD:EE:02",
                "Desk Speaker"
            ]
        );
    }

    #[test]
    fn a_device_serializes_as_the_guest_sees_it() {
        assert_eq!(
            serde_json::to_value(device("Headphones", "aa:bb:cc:dd:ee:01", true)).unwrap(),
            serde_json::json!({
                "name": "Headphones",
                "address": "AA:BB:CC:DD:EE:01",
                "connected": true,
                "kind": "headphones",
            })
        );
    }
}
