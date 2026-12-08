//! RAII `FSEventStream` lifecycle management and raw callback event decoding.

use std::ffi::{CStr, OsStr, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};
use std::slice;

use crate::fsevents_types::FsDirtyDir;
use crate::macos::fsevents_ffi as ffi;

const RECURSIVE_FLAGS: u32 = ffi::K_FS_EVENT_FLAG_MUST_SCAN_SUBDIRS
    | ffi::K_FS_EVENT_FLAG_USER_DROPPED
    | ffi::K_FS_EVENT_FLAG_KERNEL_DROPPED;

/// Parameters for creating and starting a native macOS `FSEventStream`.
pub(crate) struct StreamOptions<'a> {
    pub(crate) root: &'a Path,
    pub(crate) label: &'a CStr,
    pub(crate) since_when: u64,
    pub(crate) latency: f64,
    pub(crate) flags: u32,
}

/// Owned, started macOS `FSEventStream` + serial GCD queue that tears down cleanly on drop.
pub(crate) struct MacFsWatcher {
    stream: NonNull<c_void>,
    _queue: ffi::DispatchQueue,
}

impl Drop for MacFsWatcher {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: Every `MacFsWatcher` holds a started, queue-scheduled `FSEventStreamRef`;
        // stop -> invalidate -> release matches Apple's contract, and `_queue` drops afterward.
        unsafe {
            ffi::FSEventStreamStop(self.stream.as_ptr());
            ffi::FSEventStreamInvalidate(self.stream.as_ptr());
            ffi::FSEventStreamRelease(self.stream.as_ptr());
        }
    }
}

#[allow(unsafe_code)]
// SAFETY: `MacFsWatcher` exclusively owns `stream` and `_queue`; Apple's `FSEvents` stop,
// invalidate, release, and `dispatch_release` APIs are thread-safe from any thread.
unsafe impl Send for MacFsWatcher {}

/// Decoded batch produced by a single `FSEventStreamCallback` invocation.
#[derive(Default)]
pub(crate) struct ParsedEvents {
    pub(crate) dirs: Vec<FsDirtyDir>,
    pub(crate) max_event_id: u64,
    pub(crate) history_done: bool,
    pub(crate) rescan_reason: Option<&'static str>,
}

/// Creates, schedules, and starts a native `FSEventStream`, invoking `release(info)` on any
/// pre-stream failure so callers never leak context allocations.
pub(crate) fn open_stream(
    opts: &StreamOptions<'_>,
    callback: ffi::FsEventStreamCallback,
    info: *mut c_void,
    release: extern "C" fn(*const c_void),
) -> Option<MacFsWatcher> {
    let Some(paths) = ffi::create_single_path_cf_array(opts.root) else {
        release(info.cast_const());
        return None;
    };
    let Some(queue) = ffi::DispatchQueue::new_serial(opts.label) else {
        release(info.cast_const());
        return None;
    };

    let mut ctx = ffi::FSEventStreamContext {
        version: 0,
        info,
        retain: None,
        release: Some(release),
        copy_description: None,
    };

    #[allow(unsafe_code)]
    // SAFETY: `ctx` is a valid version-0 context; `paths` is a live `CFArrayRef` of paths.
    let raw = unsafe {
        ffi::FSEventStreamCreate(
            ptr::null(),
            callback,
            &raw mut ctx,
            paths.as_ptr(),
            opts.since_when,
            opts.latency,
            opts.flags,
        )
    };
    let Some(stream) = NonNull::new(raw) else {
        release(info.cast_const());
        return None;
    };

    #[allow(unsafe_code)]
    // SAFETY: `stream` and `queue` are valid; invalidate + release trigger `release(info)` on failure.
    unsafe {
        ffi::FSEventStreamSetDispatchQueue(stream.as_ptr(), queue.as_ptr());
        if ffi::FSEventStreamStart(stream.as_ptr()) == 0 {
            ffi::FSEventStreamInvalidate(stream.as_ptr());
            ffi::FSEventStreamRelease(stream.as_ptr());
            return None;
        }
    }

    Some(MacFsWatcher {
        stream,
        _queue: queue,
    })
}

/// Decodes raw C callback buffers from `FSEventStreamCallback` into safe Rust values.
///
/// # Safety
/// `event_paths`, `event_flags`, and `event_ids` must come from an active
/// `FSEventStreamCallback` invocation with `num_events` elements.
#[allow(unsafe_code)]
pub(crate) unsafe fn parse_raw_events(
    num_events: usize,
    event_paths: *mut c_void,
    event_flags: *const u32,
    event_ids: *const u64,
) -> ParsedEvents {
    let mut out = ParsedEvents::default();
    if num_events == 0 || event_paths.is_null() || event_flags.is_null() || event_ids.is_null() {
        return out;
    }

    // SAFETY: CoreServices guarantees all three buffers hold `num_events` valid elements for
    // the callback duration, and non-null + `num_events > 0` were checked above.
    let (paths, flags, ids) = unsafe {
        (
            slice::from_raw_parts(event_paths.cast::<*const libc::c_char>(), num_events),
            slice::from_raw_parts(event_flags, num_events),
            slice::from_raw_parts(event_ids, num_events),
        )
    };

    for i in 0..num_events {
        let flag = flags[i];
        if (flag & ffi::K_FS_EVENT_FLAG_HISTORY_DONE) != 0 {
            out.history_done = true;
            continue;
        }
        if (flag & ffi::K_FS_EVENT_FLAG_IDS_WRAPPED) != 0 {
            out.rescan_reason = Some("FSEvents event IDs wrapped");
            continue;
        }
        if (flag & ffi::K_FS_EVENT_FLAG_ROOT_CHANGED) != 0 {
            out.rescan_reason = Some("watched root directory changed");
            continue;
        }
        let bytes = if paths[i].is_null() {
            &[][..]
        } else {
            // SAFETY: Non-null entry in `eventPaths` is a valid NUL-terminated C string.
            unsafe { CStr::from_ptr(paths[i]).to_bytes() }
        };
        if bytes.is_empty() {
            let dropped = (flag
                & (ffi::K_FS_EVENT_FLAG_USER_DROPPED | ffi::K_FS_EVENT_FLAG_KERNEL_DROPPED))
                != 0;
            if dropped {
                out.rescan_reason = Some("FSEvents dropped events");
            }
            continue;
        }
        out.dirs.push(FsDirtyDir {
            path: PathBuf::from(OsStr::from_bytes(bytes)),
            recursive: (flag & RECURSIVE_FLAGS) != 0,
        });
        out.max_event_id = out.max_event_id.max(ids[i]);
    }
    out
}
