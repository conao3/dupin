use std::path::{Path, PathBuf};
use std::sync::mpsc;

use super::{Scope, canonical_root};

type CFTypeRef = *const std::ffi::c_void;
type FSEventStreamRef = *mut std::ffi::c_void;
type FSEventId = u64;
type FSEventFlags = u32;
type CFTimeInterval = f64;
const USE_CF_TYPES: u32 = 1;
const WATCH_ROOT: u32 = 4;
const FILE_EVENTS: u32 = 16;
const ROOT_CHANGED: u32 = 0x20;

#[repr(C)]
struct FSEventStreamContext {
    version: isize,
    info: *mut std::ffi::c_void,
    retain: Option<unsafe extern "C" fn(*const std::ffi::c_void) -> *const std::ffi::c_void>,
    release: Option<unsafe extern "C" fn(*const std::ffi::c_void)>,
    copy_description: Option<unsafe extern "C" fn(*const std::ffi::c_void) -> CFTypeRef>,
}

struct WatchContext {
    events: mpsc::Sender<bool>,
    roots: Vec<(PathBuf, Scope)>,
}

type FSEventCallback = unsafe extern "C" fn(
    FSEventStreamRef,
    *mut std::ffi::c_void,
    usize,
    *mut std::ffi::c_void,
    *const FSEventFlags,
    *const FSEventId,
);

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventStreamCreate(
        allocator: CFTypeRef,
        callback: FSEventCallback,
        context: *mut FSEventStreamContext,
        paths: CFTypeRef,
        since_when: FSEventId,
        latency: CFTimeInterval,
        flags: u32,
    ) -> FSEventStreamRef;
    fn FSEventStreamSetDispatchQueue(stream: FSEventStreamRef, queue: *mut std::ffi::c_void);
    fn FSEventStreamStart(stream: FSEventStreamRef) -> u8;
    fn FSEventStreamStop(stream: FSEventStreamRef);
    fn FSEventStreamInvalidate(stream: FSEventStreamRef);
    fn FSEventStreamRelease(stream: FSEventStreamRef);
}

unsafe extern "C" {
    fn dispatch_queue_create(
        label: *const std::ffi::c_char,
        attr: *const std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn dispatch_sync_f(
        queue: *mut std::ffi::c_void,
        context: *mut std::ffi::c_void,
        work: unsafe extern "C" fn(*mut std::ffi::c_void),
    );
    fn dispatch_release(object: *mut std::ffi::c_void);
}

pub(super) struct Stream {
    stream: FSEventStreamRef,
    queue: *mut std::ffi::c_void,
    context: *mut WatchContext,
    started: bool,
}

// SAFETY: the stream delivers only on its serial queue, and Drop drains that queue.
unsafe impl Send for Stream {}

impl Stream {
    pub(super) fn start(
        roots: Vec<(PathBuf, Scope)>,
        events: mpsc::Sender<bool>,
    ) -> Result<Self, &'static str> {
        use objc2::rc::Retained;
        use objc2_foundation::{NSArray, NSString};

        let roots: Vec<_> = roots
            .into_iter()
            .map(|(root, scope)| (canonical_root(&root), scope))
            .collect();
        let flags = flags(&roots);
        let paths: Vec<Retained<NSString>> = existing_ancestors(&roots)
            .iter()
            .filter_map(|path| path.to_str().map(NSString::from_str))
            .collect();
        if paths.is_empty() {
            return Err("no paths can be watched");
        }
        let paths = NSArray::from_retained_slice(&paths);
        let context_info = Box::into_raw(Box::new(WatchContext { events, roots })).cast::<std::ffi::c_void>();
        let mut context = FSEventStreamContext {
            version: 0,
            info: context_info,
            retain: None,
            release: None,
            copy_description: None,
        };
        // SAFETY: FSEvents retains the roots while the stream is alive. The callback context stays
        // allocated until the stream is invalidated.
        let stream = unsafe {
            FSEventStreamCreate(
                std::ptr::null(),
                paths_changed,
                &mut context,
                Retained::as_ptr(&paths).cast(),
                u64::MAX,
                0.5,
                flags,
            )
        };
        if stream.is_null() {
            // SAFETY: context_info was allocated immediately above and is still uniquely owned.
            drop(unsafe { Box::from_raw(context_info.cast::<WatchContext>()) });
            return Err("could not create the FSEvents stream");
        }
        let queue = unsafe { dispatch_queue_create(c"dupin-path-watch".as_ptr(), std::ptr::null()) };
        if queue.is_null() {
            unsafe {
                FSEventStreamRelease(stream);
                drop(Box::from_raw(context_info.cast::<WatchContext>()));
            }
            return Err("could not create the path watcher queue");
        }
        unsafe { FSEventStreamSetDispatchQueue(stream, queue) };
        let mut opened = Stream {
            stream,
            queue,
            context: context_info.cast(),
            started: false,
        };
        if unsafe { FSEventStreamStart(stream) } == 0 {
            return Err("could not start the FSEvents stream");
        }
        opened.started = true;
        Ok(opened)
    }
}

unsafe extern "C" fn drained(_: *mut std::ffi::c_void) {}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: Stop delivery and drain already queued callbacks before freeing their context.
        unsafe {
            if self.started {
                FSEventStreamStop(self.stream);
            }
            FSEventStreamInvalidate(self.stream);
            dispatch_sync_f(self.queue, std::ptr::null_mut(), drained);
            FSEventStreamRelease(self.stream);
            drop(Box::from_raw(self.context));
            dispatch_release(self.queue);
        }
    }
}

fn flags(roots: &[(PathBuf, Scope)]) -> u32 {
    roots.iter().fold(USE_CF_TYPES, |flags, (_, scope)| {
        flags
            | match scope {
                Scope::Recursive => 0,
                Scope::Directory | Scope::Tree => WATCH_ROOT,
                Scope::Entries => WATCH_ROOT | FILE_EVENTS,
            }
    })
}

fn existing_ancestors(roots: &[(PathBuf, Scope)]) -> Vec<&Path> {
    let mut watched: Vec<_> = roots
        .iter()
        .map(|(root, _)| {
            let mut path = root.as_path();
            while !path.exists() {
                let Some(parent) = path.parent() else { break };
                path = parent;
            }
            path
        })
        .collect();
    watched.sort_unstable();
    watched.dedup();
    watched
}

unsafe extern "C" fn paths_changed(
    _stream: FSEventStreamRef,
    info: *mut std::ffi::c_void,
    count: usize,
    paths: *mut std::ffi::c_void,
    flags: *const FSEventFlags,
    _ids: *const FSEventId,
) {
    if count == 0 {
        return;
    }
    // SAFETY: the callback context lives until the stream is stopped and released.
    let context = unsafe { &*info.cast::<WatchContext>() };
    // SAFETY: UseCFTypes supplies an array of strings for the event paths.
    let paths = unsafe { &*paths.cast::<objc2_foundation::NSArray>() };
    // SAFETY: FSEvents supplies one flag for each entry in the event paths array.
    let flags = unsafe { std::slice::from_raw_parts(flags, count) };
    let root_changed = flags.iter().any(|flag| flag & ROOT_CHANGED != 0);
    if root_changed
        || paths.iter().any(|path| {
            path.downcast_ref::<objc2_foundation::NSString>()
                .is_some_and(|path| {
                    let value = path.to_string();
                    let path = Path::new(&value);
                    context
                        .roots
                        .iter()
                        .any(|(root, scope)| matches_event_path(path, root, *scope))
                })
        })
    {
        let _ = context.events.send(root_changed);
    }
}

fn matches_event_path(path: &Path, root: &Path, scope: Scope) -> bool {
    root.starts_with(path)
        || match scope {
            Scope::Recursive | Scope::Tree => path.starts_with(root),
            Scope::Directory => false,
            Scope::Entries => path.parent() == Some(root),
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shallow_scope_matches_the_root_and_its_missing_ancestors_only() {
        let root = Path::new("/home/user/.config/dupin");

        assert!(matches_event_path(root, root, Scope::Directory));
        assert!(matches_event_path(
            Path::new("/home/user/.config"),
            root,
            Scope::Directory
        ));
        assert!(matches_event_path(
            Path::new("/home/user"),
            root,
            Scope::Directory
        ));
        assert!(!matches_event_path(
            Path::new("/home/user/.config/other"),
            root,
            Scope::Directory
        ));
        assert!(!matches_event_path(
            Path::new("/home/user/.config/dupin/extra"),
            root,
            Scope::Directory
        ));
    }

    #[test]
    fn recursive_scope_also_matches_descendants() {
        let root = Path::new("/Applications");

        assert!(matches_event_path(
            Path::new("/Applications/Utilities"),
            root,
            Scope::Recursive
        ));
        assert!(!matches_event_path(
            Path::new("/ApplicationsElsewhere"),
            root,
            Scope::Recursive
        ));
    }

    #[test]
    fn entry_scope_matches_direct_children() {
        let root = Path::new("/home/user/.config/dupin/scripts");
        assert!(matches_event_path(&root.join("script.sh"), root, Scope::Entries));
        assert!(!matches_event_path(
            &root.join("nested/script.sh"),
            root,
            Scope::Entries
        ));
    }
}
