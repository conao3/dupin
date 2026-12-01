//! The Mac's paired Bluetooth devices, as IOBluetooth knows them, and macOS's Bluetooth access.
//!
//! Touching IOBluetooth while macOS hasn't been asked raises its prompt, so the backend is only
//! reached through the bluetooth service, which reads [`access`] first, and the prompt is only
//! raised by [`request_access`].
//!
//! IOBluetooth isn't thread-safe and needs a run loop, so every call into it runs on one
//! Bluetooth thread, one job at a time, while the host serves each request on a thread of its
//! own. The main thread can wait on an extension call, so it is never that thread.

use std::cell::{Cell, OnceCell};
use std::ffi::c_int;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dupin_host_services::OsAccess;
use dupin_host_services::bluetooth::{Address, Bluetooth, Device, Kind};
use objc2::rc::{Retained, autoreleasepool};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send};
use objc2_app_kit::NSApplication;
use objc2_core_bluetooth::{CBCentralManager, CBManager, CBManagerAuthorization};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopTimer, kCFRunLoopDefaultMode};
use objc2_foundation::{NSObject, NSObjectProtocol, NSOperationQueue};
use objc2_io_bluetooth::{self as io, IOBluetoothDevice};

use crate::privacy::{Access, PermissionStatus};

pub(crate) const SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth";

/// IOKit's `kIOReturnSuccess`, which objc2-io-bluetooth doesn't export.
const K_IO_RETURN_SUCCESS: c_int = 0;
/// How long the Bluetooth thread waits for a request's go-ahead before leaving the device as it
/// is, so a slow check never holds up the requests queued behind it.
const PROCEED_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a connection may take to open, within the time a chosen action has.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a connection may take to show as closed once IOBluetooth returns.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// macOS's answer for Bluetooth access, read without prompting.
pub(crate) fn access() -> Access {
    // SAFETY: The class property only reads the app's authorization; it never prompts.
    authorization(unsafe { CBManager::authorization_class() })
}

/// macOS's answer for Bluetooth access, or unavailable while macOS hasn't been asked and this
/// build can't ask.
pub(crate) fn status() -> PermissionStatus {
    match access() {
        Access::NotDetermined if !askable() => PermissionStatus::Unavailable,
        access => PermissionStatus::Access(access),
    }
}

/// Without a usage description macOS ends the app rather than prompting.
fn askable() -> bool {
    crate::bundle::info_string("NSBluetoothAlwaysUsageDescription").is_some()
}

fn authorization(raw: CBManagerAuthorization) -> Access {
    match raw {
        CBManagerAuthorization::NotDetermined => Access::NotDetermined,
        CBManagerAuthorization::Restricted => Access::Restricted,
        CBManagerAuthorization::Denied => Access::Denied,
        CBManagerAuthorization::AllowedAlways => Access::Allowed,
        _ => Access::Unknown,
    }
}

/// Asks macOS for Bluetooth access, on a deliberate press, while it hasn't been asked. macOS
/// shows its prompt when the app first makes a Bluetooth manager; the answer is read again
/// when Settings or the panel regains focus.
pub fn request_access() {
    if status() != PermissionStatus::Access(Access::NotDetermined) {
        return;
    }
    let request = RcBlock::new(|| {
        let main = MainThreadMarker::new().expect("NSOperationQueue.mainQueue runs on the main thread");
        let app = NSApplication::sharedApplication(main);
        if !app.isActive() {
            app.activate();
        }
        thread_local! {
            static MANAGER: OnceCell<Retained<CBCentralManager>> = const { OnceCell::new() };
        }
        // SAFETY: A manager with no delegate only raises the prompt; it scans for nothing.
        MANAGER.with(|manager| {
            manager.get_or_init(|| unsafe { CBCentralManager::new() });
        });
    });
    // SAFETY: The block captures nothing.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&request) };
}

/// The bluetooth service's backend: IOBluetooth's paired devices.
pub struct PairedDevices;

type Job = Box<dyn FnOnce() + Send>;

struct BluetoothThread {
    jobs: mpsc::Sender<Job>,
    run_loop: RunLoop,
}

struct RunLoop(CFRetained<CFRunLoop>);

// SAFETY: Only CFRunLoopPerformBlock and CFRunLoopWakeUp reach the run loop from other threads,
// and both may be called from any thread.
unsafe impl Send for RunLoop {}
unsafe impl Sync for RunLoop {}

thread_local! {
    static QUEUE: OnceCell<mpsc::Receiver<Job>> = const { OnceCell::new() };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Each connection being opened, kept alive until IOBluetooth reports how it ended. IOBluetooth
/// reports on the main thread's run loop, not on the thread that opened it.
static OPENING: Mutex<Vec<Held>> = Mutex::new(Vec::new());

/// Whether one attempt to open a connection failed, as its opener heard from IOBluetooth.
#[derive(Default)]
struct Attempt(AtomicBool);

struct Held(Retained<Opener>);

// SAFETY: An opener holds only an atomic flag, and NSObject's retain and release work from any
// thread; IOBluetooth calls it on the main thread.
unsafe impl Send for Held {}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

define_class!(
    /// The target IOBluetooth tells when the connection it opens for a device is made or failed.
    #[unsafe(super(NSObject))]
    #[name = "DupinBluetoothOpener"]
    #[ivars = Arc<Attempt>]
    struct Opener;

    unsafe impl NSObjectProtocol for Opener {}

    impl Opener {
        #[unsafe(method(connectionComplete:status:))]
        fn connection_complete(&self, _device: Option<&IOBluetoothDevice>, status: c_int) {
            if status != K_IO_RETURN_SUCCESS {
                self.ivars().0.store(true, Ordering::Release);
            }
            drop(self.forget());
        }
    }
);

impl Opener {
    fn new(attempt: Arc<Attempt>) -> Retained<Self> {
        // SAFETY: NSObject's init takes nothing.
        unsafe { msg_send![super(Self::alloc().set_ivars(attempt)), init] }
    }

    /// Takes this opener out of [`OPENING`], once IOBluetooth will no longer call it.
    fn forget(&self) -> Option<Held> {
        let mut opening = locked(&OPENING);
        let index = opening.iter().position(|held| std::ptr::eq(&*held.0, self))?;
        Some(opening.swap_remove(index))
    }
}

/// Runs `job` on the Bluetooth thread, started on first use, and waits for its answer.
fn on_bluetooth_thread<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> T {
    answered(submit(job))
}

fn answered<T>(answer: mpsc::Receiver<std::thread::Result<T>>) -> T {
    match answer.recv().expect("the Bluetooth thread answers every job") {
        Ok(value) => value,
        Err(panic) => resume_unwind(panic),
    }
}

/// Queues `job` on the Bluetooth thread, started on first use, and hands back where its answer
/// arrives.
fn submit<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> mpsc::Receiver<std::thread::Result<T>> {
    static THREAD: OnceLock<BluetoothThread> = OnceLock::new();
    let thread = THREAD.get_or_init(|| {
        let (jobs, queue) = mpsc::channel();
        let (started, run_loop) = mpsc::sync_channel(0);
        std::thread::Builder::new()
            .name("bluetooth".into())
            .spawn(move || {
                QUEUE.with(|cell| cell.set(queue).ok());
                let current = CFRunLoop::current().expect("every thread has a run loop");
                // SAFETY: The callback does nothing, and a run loop with no timer or source
                // returns at once instead of waiting for work.
                let idle = unsafe {
                    CFRunLoopTimer::new(None, f64::MAX, 0.0, 0, 0, Some(never), std::ptr::null_mut())
                }
                .expect("a timer");
                // SAFETY: The default mode is a constant CoreFoundation defines.
                current.add_timer(Some(&idle), unsafe { kCFRunLoopDefaultMode });
                started
                    .send(RunLoop(current))
                    .expect("the first caller waits for the run loop");
                loop {
                    CFRunLoop::run();
                }
            })
            .expect("the Bluetooth thread starts");
        BluetoothThread {
            jobs,
            run_loop: run_loop.recv().expect("the Bluetooth thread sends its run loop"),
        }
    });
    let (reply, answer) = mpsc::sync_channel(1);
    thread
        .jobs
        .send(Box::new(move || {
            let _ = reply.send(catch_unwind(AssertUnwindSafe(job)));
        }))
        .expect("the Bluetooth thread runs for the app's life");
    let drain = RcBlock::new(drain);
    // SAFETY: The block captures nothing, and runs on the Bluetooth thread in its default mode.
    unsafe {
        thread
            .run_loop
            .0
            .perform_block(kCFRunLoopDefaultMode.map(|mode| &**mode), Some(&drain));
    }
    thread.run_loop.0.wake_up();
    answer
}

/// Runs the queued jobs in turn. A job that runs the run loop to wait lets this run again
/// inside it, which waits for that job to finish instead of starting another.
fn drain() {
    if RUNNING.replace(true) {
        return;
    }
    QUEUE.with(|queue| {
        let queue = queue.get().expect("only the Bluetooth thread drains");
        while let Ok(job) = queue.try_recv() {
            job();
        }
    });
    RUNNING.set(false);
}

unsafe extern "C-unwind" fn never(_: *mut CFRunLoopTimer, _: *mut std::ffi::c_void) {}

/// The paired devices IOBluetooth holds, each with its address in canonical form.
fn paired() -> Vec<(Retained<IOBluetoothDevice>, Address)> {
    // SAFETY: Listing the paired devices reads IOBluetooth's own records.
    let Some(paired) = (unsafe { IOBluetoothDevice::pairedDevices() }) else {
        return Vec::new();
    };
    paired
        .iter()
        .filter_map(|object| {
            let device = object.downcast::<IOBluetoothDevice>().ok()?;
            // SAFETY: Reading a paired device's address.
            let address = Address::parse(&unsafe { device.addressString() }?.to_string()).ok()?;
            Some((device, address))
        })
        .collect()
}

impl Bluetooth for PairedDevices {
    fn access(&self) -> OsAccess {
        status().os_access()
    }

    fn paired(&self) -> Vec<Device> {
        on_bluetooth_thread(|| autoreleasepool(|_| paired().into_iter().map(listed).collect()))
    }

    fn set_connected(&self, address: &Address, connect: bool, proceed: &mut dyn FnMut() -> bool) {
        // The Bluetooth thread waits for `proceed`, which runs here, between its last look at
        // the device and the change, so nothing else reaches the device in between.
        let (asking, asked) = mpsc::sync_channel(1);
        let (answering, answer) = mpsc::sync_channel(1);
        let target = address.clone();
        let started = submit(move || {
            autoreleasepool(|_| {
                start(&target, connect, || {
                    asking.send(()).is_ok() && answer.recv_timeout(PROCEED_TIMEOUT).unwrap_or(false)
                })
            })
        });
        if asked.recv().is_ok() {
            let _ = answering.send(proceed());
        }
        let Some(attempt) = answered(started) else {
            return;
        };
        let address = address.clone();
        let bound = if connect { CONNECT_TIMEOUT } else { SETTLE_TIMEOUT };
        poll(bound, move || {
            autoreleasepool(|_| {
                let Some((device, _)) = find(&address) else {
                    return Some(());
                };
                // SAFETY: Reading whether a paired device is connected.
                let settled = unsafe { device.isConnected() } == connect
                    || attempt
                        .as_ref()
                        .is_some_and(|attempt| attempt.0.load(Ordering::Acquire));
                settled.then_some(())
            })
        });
    }
}

fn find(address: &Address) -> Option<(Retained<IOBluetoothDevice>, Address)> {
    paired().into_iter().find(|(_, listed)| listed == address)
}

/// Starts connecting or disconnecting the paired device at `address` once `proceed` agrees:
/// none when it didn't start, or for a connection, how this attempt ends as IOBluetooth hears.
fn start(address: &Address, connect: bool, proceed: impl FnOnce() -> bool) -> Option<Option<Arc<Attempt>>> {
    let (device, _) = find(address)?;
    // SAFETY: Reading whether a paired device is connected.
    if unsafe { device.isConnected() } == connect || !proceed() {
        return None;
    }
    if !connect {
        // Its answer can be success while the link stays up, so the link is watched whatever
        // it answers.
        // SAFETY: Closing returns once the connection is closed or the attempt failed.
        unsafe { device.closeConnection() };
        return Some(None);
    }
    let attempt = Arc::new(Attempt::default());
    let opener = Opener::new(attempt.clone());
    // Kept before the request, since IOBluetooth may report on the main thread before it returns.
    locked(&OPENING).push(Held(opener.clone()));
    // SAFETY: Opening with a target only issues the request and returns; the opener is kept
    // until IOBluetooth reports how it ended.
    if unsafe { device.openConnection_(Some(&opener)) } != K_IO_RETURN_SUCCESS {
        drop(opener.forget());
        return None;
    }
    Some(Some(attempt))
}

/// Asks `check` on the Bluetooth thread every [`POLL_INTERVAL`] until it answers or `bound`
/// passes, waiting on the caller's thread in between so the Bluetooth thread serves the jobs of
/// other requests meanwhile.
fn poll<T: Send + 'static>(
    bound: Duration,
    check: impl Fn() -> Option<T> + Send + Sync + 'static,
) -> Option<T> {
    let check = Arc::new(check);
    let deadline = Instant::now() + bound;
    loop {
        let asked = check.clone();
        if let Some(answer) = on_bluetooth_thread(move || asked()) {
            return Some(answer);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// A paired device as the service lists it.
fn listed((device, address): (Retained<IOBluetoothDevice>, Address)) -> Device {
    // SAFETY: Each reads what IOBluetooth holds of a paired device; none connects.
    let (name, connected, major, minor) = unsafe {
        (
            device.nameOrAddress().map(|name| name.to_string()),
            device.isConnected(),
            device.deviceClassMajor(),
            device.deviceClassMinor(),
        )
    };
    // A device with no name reports its address in its own form instead.
    let name = name
        .filter(|name| Address::parse(name).ok().as_ref() != Some(&address))
        .unwrap_or_default();
    Device {
        kind: kind(major, minor, &name),
        name,
        address,
        connected,
    }
}

/// What a device is, from its class of device's major and minor numbers.
fn kind(major: u32, minor: u32, name: &str) -> Kind {
    match major {
        io::kBluetoothDeviceClassMajorComputer => Kind::Computer,
        io::kBluetoothDeviceClassMajorPhone => Kind::Phone,
        io::kBluetoothDeviceClassMajorAudio => match minor {
            io::kBluetoothDeviceClassMinorAudioHeadset | io::kBluetoothDeviceClassMinorAudioHeadphones => {
                Kind::Headphones
            }
            io::kBluetoothDeviceClassMinorAudioLoudspeaker => Kind::Speaker,
            _ => Kind::Audio,
        },
        io::kBluetoothDeviceClassMajorPeripheral => match (minor & 0x30, minor & 0x0F) {
            (
                _,
                io::kBluetoothDeviceClassMinorPeripheral2Joystick
                | io::kBluetoothDeviceClassMinorPeripheral2Gamepad,
            ) => Kind::Gamepad,
            (
                io::kBluetoothDeviceClassMinorPeripheral1Keyboard
                | io::kBluetoothDeviceClassMinorPeripheral1Combo,
                _,
            ) => Kind::Keyboard,
            (io::kBluetoothDeviceClassMinorPeripheral1Pointing, _)
                if name.to_lowercase().contains("trackpad") =>
            {
                Kind::Trackpad
            }
            (io::kBluetoothDeviceClassMinorPeripheral1Pointing, _) => Kind::Mouse,
            _ => Kind::Peripheral,
        },
        io::kBluetoothDeviceClassMajorWearable => Kind::Wearable,
        _ => Kind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn jobs_run_one_at_a_time_on_one_thread_even_while_one_waits_on_the_run_loop() {
        let running = Arc::new(AtomicUsize::new(0));
        let callers: Vec<_> = (0..4)
            .map(|_| {
                let running = running.clone();
                std::thread::spawn(move || {
                    on_bluetooth_thread(move || {
                        assert_eq!(
                            running.fetch_add(1, Ordering::SeqCst),
                            0,
                            "another job is running"
                        );
                        for _ in 0..3 {
                            // SAFETY: The default mode is a constant CoreFoundation defines.
                            CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.01, false);
                        }
                        running.fetch_sub(1, Ordering::SeqCst);
                        std::thread::current().id()
                    })
                })
            })
            .collect();
        let threads: Vec<_> = callers.into_iter().map(|caller| caller.join().unwrap()).collect();
        assert!(threads.iter().all(|thread| *thread == threads[0]));
        assert_ne!(threads[0], std::thread::current().id());
        let panicked = std::thread::spawn(|| on_bluetooth_thread(|| panic!("a failing job")))
            .join()
            .is_err();
        assert!(panicked, "a job's panic reaches its caller");
        assert_eq!(on_bluetooth_thread(|| 1), 1, "the thread outlives a failing job");
    }

    #[test]
    fn a_job_runs_promptly_while_another_caller_polls() {
        let (polling, started) = mpsc::channel();
        let poller = std::thread::spawn(move || {
            poll(Duration::from_secs(1), move || {
                let _ = polling.send(());
                None::<()>
            })
        });
        started.recv().unwrap();
        let asked = Instant::now();
        on_bluetooth_thread(|| ());
        assert!(
            asked.elapsed() < Duration::from_millis(250),
            "{:?}",
            asked.elapsed()
        );
        assert_eq!(poller.join().unwrap(), None, "a poll ends at its bound");
    }

    #[test]
    fn a_device_class_names_its_kind() {
        for (major, minor, name, expected) in [
            (0x01, 0x03, "MacBook", Kind::Computer),
            (0x02, 0x03, "iPhone", Kind::Phone),
            (0x04, 0x06, "AirPods", Kind::Headphones),
            (0x04, 0x01, "Headset", Kind::Headphones),
            (0x04, 0x05, "Speaker", Kind::Speaker),
            (0x04, 0x08, "Car", Kind::Audio),
            (0x05, 0x10, "Magic Keyboard", Kind::Keyboard),
            (0x05, 0x30, "Keyboard with Touch ID", Kind::Keyboard),
            (0x05, 0x20, "Magic Mouse", Kind::Mouse),
            (0x05, 0x20, "Magic Trackpad", Kind::Trackpad),
            (0x05, 0x02, "Controller", Kind::Gamepad),
            (0x05, 0x01, "Joystick", Kind::Gamepad),
            (0x05, 0x05, "Pen", Kind::Peripheral),
            (0x07, 0x01, "Watch", Kind::Wearable),
            (0x06, 0x00, "Printer", Kind::Other),
            (0x1F, 0x00, "", Kind::Other),
        ] {
            assert_eq!(kind(major, minor, name), expected, "{name}");
        }
    }

    #[test]
    fn authorization_maps_to_access() {
        assert_eq!(
            authorization(CBManagerAuthorization::NotDetermined),
            Access::NotDetermined
        );
        assert_eq!(
            authorization(CBManagerAuthorization::Restricted),
            Access::Restricted
        );
        assert_eq!(authorization(CBManagerAuthorization::Denied), Access::Denied);
        assert_eq!(
            authorization(CBManagerAuthorization::AllowedAlways),
            Access::Allowed
        );
        assert_eq!(authorization(CBManagerAuthorization(9)), Access::Unknown);
    }
}
