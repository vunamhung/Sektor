//! Native macOS `FSEvents` cursor lookup, historical journal replay, and live directory watcher.

use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::fsevents_types::{FsDirtyDir, FsEventCursor, FsReplayResult, FsWatchBatch};
use crate::macos::apfs::macos_data_volume_dev;
use crate::macos::fsevents_ffi as ffi;
pub(crate) use crate::macos::fsevents_stream::MacFsWatcher;
use crate::macos::fsevents_stream::{StreamOptions, open_stream, parse_raw_events};

const REPLAY_TIMEOUT: Duration = Duration::from_millis(2500);
const WATCH_LATENCY_SECS: f64 = 0.75;

type ReplayShared = (Mutex<ReplayState>, Condvar);
type WatchCallback = Box<dyn Fn(FsWatchBatch) + Send + Sync + 'static>;

#[derive(Default)]
struct ReplayState {
    dirs: Vec<FsDirtyDir>,
    max_event_id: u64,
    rescan_reason: Option<&'static str>,
    done: bool,
}

/// Captures the current global `FSEvents` event ID and volume journal UUID for `root`.
pub(crate) fn current_fsevent_cursor(root: &Path) -> Option<FsEventCursor> {
    let dev_u64 = if root == Path::new("/") {
        macos_data_volume_dev().or_else(|| crate::stat_dev(root).ok())?
    } else {
        crate::stat_dev(root).ok()?
    };
    let dev: libc::dev_t = u32::try_from(dev_u64).ok()?.cast_signed();

    #[allow(unsafe_code)]
    // SAFETY: `FSEventsCopyUUIDForDevice` accepts any `dev_t` and returns an owned CFUUID or NULL.
    let uuid = ffi::CfRef::new(unsafe { ffi::FSEventsCopyUUIDForDevice(dev) })?;

    #[allow(unsafe_code)]
    // SAFETY: `uuid` is a valid non-null `CFUUIDRef`; `FSEventsGetCurrentEventId` is always safe.
    let (stream_uuid, event_id) = unsafe {
        (
            ffi::CFUUIDGetUUIDBytes(uuid.as_ptr()).bytes,
            ffi::FSEventsGetCurrentEventId(),
        )
    };

    Some(FsEventCursor {
        event_id,
        stream_uuid,
    })
}

/// Replays historical `FSEvents` under `root` from `since` up to the current journal cursor.
pub(crate) fn collect_fsevents_since(root: &Path, since: FsEventCursor) -> FsReplayResult {
    let Some(current) = current_fsevent_cursor(root) else {
        return FsReplayResult::Unavailable;
    };
    if since.event_id == 0
        || since.stream_uuid == [0; 16]
        || since.stream_uuid != current.stream_uuid
    {
        return full_rescan("volume FSEvents journal UUID changed", current);
    }
    if since.event_id == current.event_id {
        return FsReplayResult::Changes {
            dirs: Vec::new(),
            cursor: current,
        };
    }
    if since.event_id > current.event_id {
        return full_rescan("cached FSEvents cursor ahead of volume journal", current);
    }

    let shared: Arc<ReplayShared> = Arc::new((Mutex::new(ReplayState::default()), Condvar::new()));
    let info = Arc::into_raw(Arc::clone(&shared))
        .cast_mut()
        .cast::<c_void>();
    let opts = StreamOptions {
        root,
        label: c"com.sektor.fsevents.replay",
        since_when: since.event_id,
        latency: 0.0,
        flags: ffi::K_FS_CREATE_FLAG_NO_DEFER | ffi::K_FS_CREATE_FLAG_WATCH_ROOT,
    };
    let Some(handle) = open_stream(&opts, replay_callback, info, release_replay_ctx) else {
        return full_rescan("failed to start FSEvents replay stream", current);
    };

    let (lock, cvar) = &*shared;
    let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let (guard, _) = cvar
        .wait_timeout_while(guard, REPLAY_TIMEOUT, |st| {
            !st.done && st.rescan_reason.is_none()
        })
        .unwrap_or_else(PoisonError::into_inner);
    drop(guard);
    drop(handle);

    let mut state = lock.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(reason) = state.rescan_reason.take() {
        return full_rescan(reason, current);
    }
    if !state.done {
        return full_rescan("timed out waiting for FSEvents history replay", current);
    }
    FsReplayResult::Changes {
        dirs: std::mem::take(&mut state.dirs),
        cursor: FsEventCursor {
            event_id: state.max_event_id.max(current.event_id),
            stream_uuid: current.stream_uuid,
        },
    }
}

/// Starts a live coalesced `FSEventStream` watching `root`.
pub(crate) fn start_fs_watcher(
    root: &Path,
    since_event_id: Option<u64>,
    on_batch: WatchCallback,
) -> Option<MacFsWatcher> {
    let info = Box::into_raw(Box::new(on_batch)).cast::<c_void>();
    let opts = StreamOptions {
        root,
        label: c"com.sektor.fsevents.watch",
        since_when: since_event_id.unwrap_or(ffi::K_FS_EVENT_ID_SINCE_NOW),
        latency: WATCH_LATENCY_SECS,
        flags: ffi::K_FS_CREATE_FLAG_WATCH_ROOT,
    };
    open_stream(&opts, watch_callback, info, release_watch_ctx)
}

fn full_rescan(reason: &str, cursor: FsEventCursor) -> FsReplayResult {
    FsReplayResult::FullRescanRequired {
        reason: reason.to_owned(),
        cursor,
    }
}

extern "C" fn replay_callback(
    _stream: *const c_void,
    info: *mut c_void,
    num_events: usize,
    paths: *mut c_void,
    flags: *const u32,
    ids: *const u64,
) {
    if info.is_null() {
        return;
    }
    #[allow(unsafe_code)]
    // SAFETY: `info` is a live `Arc<ReplayShared>` retained by the stream; arrays are valid.
    let (shared, parsed) = unsafe {
        (
            &*info.cast::<ReplayShared>(),
            parse_raw_events(num_events, paths, flags, ids),
        )
    };
    let mut state = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
    if state.done || state.rescan_reason.is_some() {
        return;
    }
    state.dirs.extend(parsed.dirs);
    state.max_event_id = state.max_event_id.max(parsed.max_event_id);
    if parsed.rescan_reason.is_some() {
        state.rescan_reason = parsed.rescan_reason;
    }
    if parsed.history_done {
        state.done = true;
    }
    if state.done || state.rescan_reason.is_some() {
        shared.1.notify_all();
    }
}

extern "C" fn watch_callback(
    _stream: *const c_void,
    info: *mut c_void,
    num_events: usize,
    paths: *mut c_void,
    flags: *const u32,
    ids: *const u64,
) {
    if info.is_null() {
        return;
    }
    #[allow(unsafe_code)]
    // SAFETY: Raw arrays were supplied by CoreServices for this callback invocation.
    let parsed = unsafe { parse_raw_events(num_events, paths, flags, ids) };
    let rescan_required = parsed.rescan_reason.is_some();
    if parsed.dirs.is_empty() && !rescan_required {
        return;
    }
    let batch = FsWatchBatch {
        dirs: parsed.dirs,
        latest_event_id: parsed.max_event_id,
        rescan_required,
    };
    #[allow(unsafe_code)]
    // SAFETY: `info` is a live `Box<WatchCallback>` owned by the stream until release.
    let cb = unsafe { &*info.cast::<WatchCallback>() };
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(batch))).is_err() {
        tracing::warn!("FSEvents live watcher callback panicked");
    }
}

extern "C" fn release_replay_ctx(info: *const c_void) {
    if !info.is_null() {
        #[allow(unsafe_code)]
        // SAFETY: Reclaims the single `Arc::into_raw` reference transferred to the stream.
        unsafe {
            drop(Arc::from_raw(info.cast::<ReplayShared>()));
        }
    }
}

extern "C" fn release_watch_ctx(info: *const c_void) {
    if !info.is_null() {
        #[allow(unsafe_code)]
        // SAFETY: Reclaims the single `Box::into_raw` allocation transferred to the stream.
        unsafe {
            drop(Box::from_raw(info.cast_mut().cast::<WatchCallback>()));
        }
    }
}
