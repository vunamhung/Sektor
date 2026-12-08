//! macOS integration tests for `FSEvents` cursor lookup, journal replay, and live watcher.

use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::macos::fsevents_ffi as ffi;
use crate::macos::fsevents_stream::parse_raw_events;
use crate::{
    FsEventCursor, FsReplayResult, collect_fsevents_since, current_fsevent_cursor, start_fs_watcher,
};

struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn current_cursor_for_root_and_missing_path() {
    let cursor = current_fsevent_cursor(Path::new("/")).expect("root FSEvents cursor present");
    assert!(cursor.event_id > 0);
    assert_ne!(cursor.stream_uuid, [0; 16]);
    let missing = Path::new("/nonexistent-sektor-fsevents-path");
    assert!(current_fsevent_cursor(missing).is_none());
    assert_eq!(
        collect_fsevents_since(missing, cursor),
        FsReplayResult::Unavailable
    );
}

#[test]
fn replay_handles_fast_path_and_uuid_mismatch() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let root = fs::canonicalize(dir.path()).expect("canonicalize tempdir");
    let current = current_fsevent_cursor(&root).expect("tempdir cursor present");

    // Fast path (or no mutations inside `root`): sibling tests may bump the global event_id in
    // `$TMPDIR`, so assert that no changes occurred under `root` itself.
    let fast = collect_fsevents_since(&root, current);
    match fast {
        FsReplayResult::Changes { dirs, cursor } => {
            assert!(
                dirs.iter().all(|d| !d.path.starts_with(&root)),
                "unexpected changes inside untouched tempdir {root:?}: {dirs:?}"
            );
            assert!(cursor.event_id >= current.event_id);
            assert_eq!(cursor.stream_uuid, current.stream_uuid);
        }
        other => panic!("expected Changes, got {other:?}"),
    }

    // Cursor strictly ahead of the OS journal must force a full rescan (never rewind silently).
    let ahead = collect_fsevents_since(
        &root,
        FsEventCursor {
            event_id: current.event_id.saturating_add(1_000_000),
            stream_uuid: current.stream_uuid,
        },
    );
    assert!(
        matches!(ahead, FsReplayResult::FullRescanRequired { .. }),
        "expected FullRescanRequired when cursor is ahead of journal, got {ahead:?}"
    );

    // Mismatched UUID must require a full rescan.
    let mut wrong_uuid = current.stream_uuid;
    wrong_uuid[0] ^= 0xFF;
    let rescan = collect_fsevents_since(
        &root,
        FsEventCursor {
            event_id: current.event_id.saturating_sub(1).max(1),
            stream_uuid: wrong_uuid,
        },
    );
    assert!(
        matches!(rescan, FsReplayResult::FullRescanRequired { .. }),
        "expected FullRescanRequired on UUID mismatch, got {rescan:?}"
    );
}

#[test]
fn replay_detects_newly_created_file_in_tempdir() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let root = fs::canonicalize(dir.path()).expect("canonicalize tempdir");
    let before = current_fsevent_cursor(&root).expect("capture before cursor");

    fs::write(root.join("replay_probe.txt"), b"hello fsevents").expect("write probe file");

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut detected = false;
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(150));
        match collect_fsevents_since(&root, before) {
            FsReplayResult::Changes { dirs, cursor } => {
                if dirs
                    .iter()
                    .any(|d| d.path == root || d.path.starts_with(&root))
                {
                    assert!(cursor.event_id > before.event_id);
                    assert_eq!(cursor.stream_uuid, before.stream_uuid);
                    detected = true;
                    break;
                }
            }
            FsReplayResult::FullRescanRequired { reason, .. } => {
                panic!("unexpected FullRescanRequired during replay test: {reason}");
            }
            FsReplayResult::Unavailable => {
                panic!("unexpected Unavailable during macOS replay test");
            }
        }
    }

    assert!(
        detected,
        "expected collect_fsevents_since to report dirty dir for {}",
        root.display()
    );
}

#[test]
fn live_watcher_receives_batch_and_drops_cleanly() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let root = fs::canonicalize(dir.path()).expect("canonicalize tempdir");

    let released = Arc::new(AtomicBool::new(false));
    let drop_flag = DropFlag(Arc::clone(&released));
    let (tx, rx) = mpsc::channel();
    let watcher = start_fs_watcher(&root, None, move |batch| {
        let _keep_alive = &drop_flag;
        let _ = tx.send(batch);
    })
    .expect("start live macOS FSEvents watcher");

    thread::sleep(Duration::from_millis(100));
    fs::write(root.join("live_probe.txt"), b"live watch payload").expect("write live probe");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut received = false;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining.min(Duration::from_millis(500))) {
            Ok(batch) => {
                if batch.rescan_required
                    || batch
                        .dirs
                        .iter()
                        .any(|d| d.path == root || d.path.starts_with(&root))
                {
                    received = true;
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    drop(watcher);
    let release_deadline = Instant::now() + Duration::from_secs(2);
    while !released.load(Ordering::SeqCst) && Instant::now() < release_deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        received,
        "expected live FsWatcher to deliver batch for {}",
        root.display()
    );
    assert!(
        released.load(Ordering::SeqCst),
        "expected CoreServices release callback to drop watcher context"
    );
}

#[test]
fn parse_raw_events_decodes_flags_and_skips_sentinels() {
    let mut paths = [
        c"/tmp/plain".as_ptr(),
        c"/tmp/recursive".as_ptr(),
        c"".as_ptr(),
        ptr::null(),
        c"/tmp/history_sentinel".as_ptr(),
        c"/tmp/root_changed".as_ptr(),
    ];
    let flags = [
        0,
        ffi::K_FS_EVENT_FLAG_MUST_SCAN_SUBDIRS,
        ffi::K_FS_EVENT_FLAG_USER_DROPPED,
        ffi::K_FS_EVENT_FLAG_KERNEL_DROPPED,
        ffi::K_FS_EVENT_FLAG_HISTORY_DONE,
        ffi::K_FS_EVENT_FLAG_ROOT_CHANGED,
    ];
    let ids = [10, 42, 15, 20, 999, 0];

    #[allow(unsafe_code)]
    // SAFETY: All three arrays have length 6 and point to valid static C strings or NULL.
    let parsed = unsafe {
        parse_raw_events(
            paths.len(),
            paths.as_mut_ptr().cast::<c_void>(),
            flags.as_ptr(),
            ids.as_ptr(),
        )
    };

    assert!(parsed.history_done);
    assert!(parsed.rescan_reason.is_some());
    assert_eq!(parsed.max_event_id, 42);
    assert_eq!(parsed.dirs.len(), 2);
    assert_eq!(parsed.dirs[0].path, PathBuf::from("/tmp/plain"));
    assert!(!parsed.dirs[0].recursive);
    assert_eq!(parsed.dirs[1].path, PathBuf::from("/tmp/recursive"));
    assert!(parsed.dirs[1].recursive);

    #[allow(unsafe_code)]
    // SAFETY: Zero-length / null-pointer calls must return an empty `ParsedEvents` immediately.
    let empty = unsafe { parse_raw_events(0, ptr::null_mut(), ptr::null(), ptr::null()) };
    assert_eq!(empty.dirs, Vec::new());
    assert!(!empty.history_done);
    assert!(empty.rescan_reason.is_none());

    // Dropped event with null/empty path must trigger rescan without advancing max_event_id.
    let mut drop_paths = [ptr::null(), c"".as_ptr()];
    let drop_flags = [
        ffi::K_FS_EVENT_FLAG_KERNEL_DROPPED,
        ffi::K_FS_EVENT_FLAG_USER_DROPPED,
    ];
    let drop_ids = [77, 88];
    #[allow(unsafe_code)]
    // SAFETY: All three arrays have length 2 and contain valid pointers/nulls.
    let dropped = unsafe {
        parse_raw_events(
            drop_paths.len(),
            drop_paths.as_mut_ptr().cast::<c_void>(),
            drop_flags.as_ptr(),
            drop_ids.as_ptr(),
        )
    };
    assert!(dropped.rescan_reason.is_some());
    assert_eq!(dropped.max_event_id, 0);
    assert_eq!(dropped.dirs, Vec::new());
}
