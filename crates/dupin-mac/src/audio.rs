//! The Mac's sound devices, through CoreAudio's property API: the devices that can be the
//! default output or input, and setting the default, an output's volume and its mute. No
//! macOS access guards any of it.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{NonNull, null};
use std::time::{Duration, Instant};

use dupin_host_services::audio::{Audio, Device, Devices, Direction, Transport};
use dupin_host_services::{Authority, ServiceError};
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectHasProperty, AudioObjectID,
    AudioObjectIsPropertySettable, AudioObjectPropertyAddress, AudioObjectPropertyElement,
    AudioObjectPropertyScope, AudioObjectPropertySelector, AudioObjectSetPropertyData,
    kAudioDevicePropertyDeviceCanBeDefaultDevice, kAudioDevicePropertyDeviceIsAlive,
    kAudioDevicePropertyDeviceUID, kAudioDevicePropertyIsHidden, kAudioDevicePropertyMute,
    kAudioDevicePropertyStreams, kAudioDevicePropertyTransportType, kAudioDeviceTransportTypeAggregate,
    kAudioDeviceTransportTypeAirPlay, kAudioDeviceTransportTypeBluetooth,
    kAudioDeviceTransportTypeBluetoothLE, kAudioDeviceTransportTypeBuiltIn,
    kAudioDeviceTransportTypeContinuityCaptureWired, kAudioDeviceTransportTypeContinuityCaptureWireless,
    kAudioDeviceTransportTypeDisplayPort, kAudioDeviceTransportTypeFireWire, kAudioDeviceTransportTypeHDMI,
    kAudioDeviceTransportTypePCI, kAudioDeviceTransportTypeThunderbolt, kAudioDeviceTransportTypeUSB,
    kAudioDeviceTransportTypeVirtual, kAudioHardwareBadDeviceError, kAudioHardwareBadObjectError,
    kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDefaultOutputDevice,
    kAudioHardwarePropertyDevices, kAudioObjectPropertyElementMain, kAudioObjectPropertyName,
    kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput, kAudioObjectPropertyScopeOutput,
    kAudioObjectSystemObject,
};
use objc2_core_foundation::{CFRetained, CFString};

/// The audio service's backend: every device CoreAudio lists that isn't hidden.
pub struct SoundDevices;

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
/// More devices than any Mac has, so a broken answer can't make Dupin allocate without bound.
const MAX_DEVICE_IDS: usize = 1024;

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
    element: AudioObjectPropertyElement,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: element,
    }
}

fn global(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    address(
        selector,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    )
}

fn has(object: AudioObjectID, address: &AudioObjectPropertyAddress) -> bool {
    // SAFETY: `address` is a valid property address for the length of the call.
    unsafe { AudioObjectHasProperty(object, NonNull::from(address)) }
}

fn settable(object: AudioObjectID, address: &AudioObjectPropertyAddress) -> bool {
    let mut settable = 0u8;
    // SAFETY: both pointers are valid for the length of the call.
    let status = unsafe {
        AudioObjectIsPropertySettable(object, NonNull::from(address), NonNull::from(&mut settable))
    };
    status == 0 && settable != 0
}

/// A property whose value is one plain `T`, such as a `u32` or an `f32`.
fn get<T: Copy + Default>(object: AudioObjectID, address: &AudioObjectPropertyAddress) -> Option<T> {
    read(object, address, T::default())
}

fn read<T: Copy>(object: AudioObjectID, address: &AudioObjectPropertyAddress, mut value: T) -> Option<T> {
    let mut size = u32::try_from(size_of::<T>()).ok()?;
    // SAFETY: `value` has room for `size` bytes, and CoreAudio writes at most that many.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast::<c_void>(),
        )
    };
    (status == 0 && size as usize == size_of::<T>()).then_some(value)
}

fn set<T: Copy>(object: AudioObjectID, address: &AudioObjectPropertyAddress, value: T) -> Result<(), i32> {
    let size = u32::try_from(size_of::<T>()).map_err(|_| -1)?;
    // SAFETY: `value` is `size` bytes, which CoreAudio only reads.
    let status = unsafe {
        AudioObjectSetPropertyData(
            object,
            NonNull::from(address),
            0,
            null(),
            size,
            NonNull::from(&value).cast::<c_void>(),
        )
    };
    match status {
        0 => Ok(()),
        status => Err(status),
    }
}

/// A property whose value is a `CFString` the caller owns, such as a device's name or UID.
fn string(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let raw = read::<*const CFString>(object, &global(selector), null())?;
    // SAFETY: these properties return a +1 reference, which the `CFRetained` now owns.
    let owned = unsafe { CFRetained::from_raw(NonNull::new(raw.cast_mut())?) };
    Some(owned.to_string())
}

fn size(object: AudioObjectID, address: &AudioObjectPropertyAddress) -> Option<u32> {
    let mut size = 0u32;
    // SAFETY: both pointers are valid for the length of the call.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            object,
            NonNull::from(address),
            0,
            null(),
            NonNull::from(&mut size),
        )
    };
    (status == 0).then_some(size)
}

fn device_ids() -> Result<Vec<AudioObjectID>, ServiceError> {
    let failed = || ServiceError::Failed("CoreAudio didn't list the sound devices.".into());
    let address = global(kAudioHardwarePropertyDevices);
    let bytes = size(SYSTEM, &address).ok_or_else(failed)?;
    let count = (bytes as usize / size_of::<AudioObjectID>()).min(MAX_DEVICE_IDS);
    let mut ids: Vec<AudioObjectID> = vec![0; count];
    let mut size = u32::try_from(count * size_of::<AudioObjectID>()).map_err(|_| failed())?;
    if count == 0 {
        return Ok(ids);
    }
    // SAFETY: `ids` has room for `size` bytes, and CoreAudio writes at most that many.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::new(ids.as_mut_ptr().cast::<c_void>()).ok_or_else(failed)?,
        )
    };
    if status != 0 {
        return Err(failed());
    }
    ids.truncate(size as usize / size_of::<AudioObjectID>());
    Ok(ids)
}

fn scope(direction: Direction) -> AudioObjectPropertyScope {
    match direction {
        Direction::Output => kAudioObjectPropertyScopeOutput,
        Direction::Input => kAudioObjectPropertyScopeInput,
    }
}

fn default_selector(direction: Direction) -> AudioObjectPropertySelector {
    match direction {
        Direction::Output => kAudioHardwarePropertyDefaultOutputDevice,
        Direction::Input => kAudioHardwarePropertyDefaultInputDevice,
    }
}

/// Whether the device has streams for `direction` and may be its default, as the devices
/// Sound settings lists can.
fn serves(device: AudioObjectID, direction: Direction) -> bool {
    let streams = address(
        kAudioDevicePropertyStreams,
        scope(direction),
        kAudioObjectPropertyElementMain,
    );
    let can_default = address(
        kAudioDevicePropertyDeviceCanBeDefaultDevice,
        scope(direction),
        kAudioObjectPropertyElementMain,
    );
    size(device, &streams).is_some_and(|bytes| bytes > 0)
        && get::<u32>(device, &can_default).unwrap_or(0) != 0
}

#[allow(deprecated)]
const TRANSPORTS: [(u32, Transport); 15] = [
    (kAudioDeviceTransportTypeBuiltIn, Transport::BuiltIn),
    (kAudioDeviceTransportTypeBluetooth, Transport::Bluetooth),
    (kAudioDeviceTransportTypeBluetoothLE, Transport::Bluetooth),
    (kAudioDeviceTransportTypeUSB, Transport::Usb),
    (kAudioDeviceTransportTypeAirPlay, Transport::AirPlay),
    (kAudioDeviceTransportTypeHDMI, Transport::Hdmi),
    (kAudioDeviceTransportTypeDisplayPort, Transport::DisplayPort),
    (kAudioDeviceTransportTypeThunderbolt, Transport::Thunderbolt),
    (kAudioDeviceTransportTypeFireWire, Transport::FireWire),
    (kAudioDeviceTransportTypePCI, Transport::Pci),
    (kAudioDeviceTransportTypeVirtual, Transport::Virtual),
    (kAudioDeviceTransportTypeAggregate, Transport::Aggregate),
    (
        kAudioDeviceTransportTypeContinuityCaptureWired,
        Transport::Continuity,
    ),
    (
        kAudioDeviceTransportTypeContinuityCaptureWireless,
        Transport::Continuity,
    ),
    // Older macOS reports Continuity Capture under this one code.
    (
        objc2_core_audio::kAudioDeviceTransportTypeContinuityCapture,
        Transport::Continuity,
    ),
];

fn transport(device: AudioObjectID) -> Transport {
    get::<u32>(device, &global(kAudioDevicePropertyTransportType))
        .and_then(|kind| TRANSPORTS.iter().find(|(code, _)| *code == kind))
        .map_or(Transport::Other, |(_, transport)| *transport)
}

/// The virtual main volume (`kAudioHardwareServiceDeviceProperty_VirtualMainVolume`), a
/// `Float32` from 0 to 1: the control the menu bar's slider sets. It is one value even for a
/// device whose volume controls are only per channel, as AirPods' are, and setting it keeps the
/// channels' balance, where setting them one by one would reset it.
const VIRTUAL_MAIN_VOLUME: AudioObjectPropertySelector = u32::from_be_bytes(*b"vmvc");

fn volume(device: AudioObjectID) -> Option<f64> {
    let volume =
        get::<f32>(device, &control(device, VIRTUAL_MAIN_VOLUME)?).filter(|volume| volume.is_finite())?;
    // A 32-bit scalar such as 0.19 widens to 0.18999995; four places is finer than any device's
    // steps.
    Some((f64::from(volume) * 10_000.0).round() / 10_000.0)
}

/// The output's main control for `selector`, when it has one Dupin can set. A device with only
/// per-channel mutes has none for mute: muting a stereo pair could leave other channels playing.
fn control(
    device: AudioObjectID,
    selector: AudioObjectPropertySelector,
) -> Option<AudioObjectPropertyAddress> {
    let main = address(
        selector,
        kAudioObjectPropertyScopeOutput,
        kAudioObjectPropertyElementMain,
    );
    (has(device, &main) && settable(device, &main)).then_some(main)
}

fn muted(device: AudioObjectID) -> Option<bool> {
    get::<u32>(device, &control(device, kAudioDevicePropertyMute)?).map(|muted| muted != 0)
}

fn default_device(direction: Direction) -> Option<AudioObjectID> {
    get::<AudioObjectID>(SYSTEM, &global(default_selector(direction))).filter(|id| *id != 0)
}

/// The listed device with this UID, as CoreAudio numbers it now.
fn find(direction: Direction, uid: &str) -> Result<AudioObjectID, ServiceError> {
    device_ids()?
        .into_iter()
        .find(|device| {
            listable(*device)
                && serves(*device, direction)
                && string(*device, kAudioDevicePropertyDeviceUID).as_deref() == Some(uid)
        })
        .ok_or_else(|| gone(direction))
}

fn alive(device: AudioObjectID) -> bool {
    get::<u32>(device, &global(kAudioDevicePropertyDeviceIsAlive)).is_some_and(|alive| alive != 0)
}

fn listable(device: AudioObjectID) -> bool {
    get::<u32>(device, &global(kAudioDevicePropertyIsHidden)).unwrap_or(0) == 0
}

fn gone(direction: Direction) -> ServiceError {
    let noun = match direction {
        Direction::Output => "output",
        Direction::Input => "input",
    };
    ServiceError::NotFound(format!("the {noun} device went away"))
}

/// A refusal from CoreAudio as the service reports it: a device unplugged since it was found
/// is gone, anything else a failure.
fn refused(direction: Direction, what: &str) -> impl FnOnce(i32) -> ServiceError {
    move |status| {
        if [kAudioHardwareBadDeviceError, kAudioHardwareBadObjectError].contains(&status) {
            gone(direction)
        } else {
            ServiceError::Failed(format!("CoreAudio didn't {what} (error {status})."))
        }
    }
}

/// How long Dupin waits for CoreAudio to apply a change, which it may do after the call that
/// asked for it returns, before reading the device back.
const SETTLE: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(10);

/// Waits up to [`SETTLE`] for `done`; the service reads the device back either way, so a
/// device slower than that shows as it still is.
fn settled(done: impl Fn() -> bool) {
    let deadline = Instant::now() + SETTLE;
    while !done() && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
}

/// Why an output found a moment ago has no control: it was unplugged in between, or it never
/// had one.
fn missing(id: &str, unsupported: &str) -> ServiceError {
    match find(Direction::Output, id) {
        Ok(_) => ServiceError::Unsupported(unsupported.into()),
        Err(error) => error,
    }
}

impl Audio for SoundDevices {
    fn devices(&self) -> Result<Devices, ServiceError> {
        let defaults = (
            default_device(Direction::Output),
            default_device(Direction::Input),
        );
        let mut devices = Devices::default();
        for device in device_ids()?.into_iter().filter(|device| listable(*device)) {
            let Some(id) = string(device, kAudioDevicePropertyDeviceUID) else {
                continue;
            };
            let name = string(device, kAudioObjectPropertyName).unwrap_or_default();
            let transport = transport(device);
            let output = serves(device, Direction::Output).then(|| (volume(device), muted(device)));
            let input = serves(device, Direction::Input);
            // A device unplugged while it was read answers nothing for what was left, so it would
            // be listed without its volume or mute, as if it had none; it is left out instead.
            if !alive(device) {
                continue;
            }
            if let Some((volume, muted)) = output {
                devices.outputs.push(Device {
                    id: id.clone(),
                    name: name.clone(),
                    transport,
                    default: defaults.0 == Some(device),
                    volume,
                    muted,
                });
            }
            if input {
                devices.inputs.push(Device {
                    id,
                    name,
                    transport,
                    default: defaults.1 == Some(device),
                    volume: None,
                    muted: None,
                });
            }
        }
        Ok(devices)
    }

    fn set_default(
        &self,
        direction: Direction,
        id: &str,
        authority: Authority<'_>,
    ) -> Result<(), ServiceError> {
        let device = find(direction, id)?;
        authority.check()?;
        set(SYSTEM, &global(default_selector(direction)), device)
            .map_err(refused(direction, "change the default device"))?;
        settled(|| default_device(direction) == Some(device));
        Ok(())
    }

    fn set_volume(&self, id: &str, volume: f64, authority: Authority<'_>) -> Result<(), ServiceError> {
        let device = find(Direction::Output, id)?;
        let Some(control) = control(device, VIRTUAL_MAIN_VOLUME) else {
            return Err(missing(id, "the device has no volume Dupin can set"));
        };
        let before = self::volume(device);
        authority.check()?;
        // CoreAudio takes a 32-bit scalar; the service has already held it to 0–1.
        #[allow(clippy::cast_possible_truncation)]
        set(device, &control, volume as f32).map_err(refused(Direction::Output, "change the volume"))?;
        // A device may round the volume to its own steps, so for a new volume any move away
        // from the old one, at the four places Dupin reads, means it took the change; the
        // service reads back what it took either way.
        if let Some(before) = before.filter(|before| (before - volume).abs() >= 0.0001) {
            settled(|| self::volume(device).is_some_and(|now| (now - before).abs() >= 0.0001));
        }
        Ok(())
    }

    fn set_muted(&self, id: &str, muted: bool, authority: Authority<'_>) -> Result<(), ServiceError> {
        let device = find(Direction::Output, id)?;
        let Some(control) = control(device, kAudioDevicePropertyMute) else {
            return Err(missing(id, "the device can't be muted"));
        };
        authority.check()?;
        set(device, &control, u32::from(muted)).map_err(refused(Direction::Output, "change mute"))?;
        settled(|| self::muted(device) == Some(muted));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads only, whatever devices the Mac has, none on a CI runner: what CoreAudio answers fits
    /// the sizes read, and each direction has one default at most.
    #[test]
    fn listing_the_devices_reads_coreaudio_without_failing() {
        let devices = SoundDevices.devices().unwrap();
        for listed in [&devices.outputs, &devices.inputs] {
            assert!(listed.iter().filter(|device| device.default).count() <= 1);
            assert!(listed.iter().all(|device| !device.id.is_empty()));
        }
        assert!(devices.inputs.iter().all(|device| device.volume.is_none()));
        assert!(
            devices
                .outputs
                .iter()
                .filter_map(|device| device.volume)
                .all(|volume| (0.0..=1.0).contains(&volume))
        );
    }
}
