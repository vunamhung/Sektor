//! Cross-platform types for filesystem event cursors, replay results, and live watchers.

use std::fmt;
use std::path::PathBuf;

/// Persistent `FSEvents` journal cursor identifying a volume stream and event position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FsEventCursor {
    /// Global monotonic filesystem event identifier.
    pub event_id: u64,
    /// 16-byte UUID identifying the volume's event journal stream.
    pub stream_uuid: [u8; 16],
}

/// Directory reported as modified by the OS filesystem event stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsDirtyDir {
    /// Path to the directory that changed.
    pub path: PathBuf,
    /// When `true`, descendants below `path` must also be rescanned.
    pub recursive: bool,
}

/// Outcome of replaying historical filesystem events since a previously saved cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsReplayResult {
    /// Incremental directory changes replayed up to `cursor`.
    Changes {
        /// Directories modified since the previous cursor.
        dirs: Vec<FsDirtyDir>,
        /// Updated cursor reflecting the latest event position.
        cursor: FsEventCursor,
    },
    /// Journal could not be replayed incrementally; a full rescan is required.
    FullRescanRequired {
        /// Reason why incremental replay could not be completed.
        reason: String,
        /// Current cursor to store after the full rescan completes.
        cursor: FsEventCursor,
    },
    /// Filesystem event replay is not available on this platform or path.
    Unavailable,
}

/// Coalesced batch of live filesystem events emitted by [`FsWatcher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsWatchBatch {
    /// Directories modified in this batch.
    pub dirs: Vec<FsDirtyDir>,
    /// Highest event ID observed in this batch (`0` if none carried a non-zero ID).
    pub latest_event_id: u64,
    /// When `true`, event IDs wrapped or the watched root changed; rescan required.
    pub rescan_required: bool,
}

/// RAII handle for an active OS filesystem watcher stream.
///
/// Dropping this handle stops event delivery and releases all underlying OS resources.
/// On platforms without native watcher support this is a zero-cost no-op handle.
pub struct FsWatcher {
    #[cfg(target_os = "macos")]
    _inner: crate::macos::fsevents::MacFsWatcher,
    #[cfg(not(target_os = "macos"))]
    _private: (),
}

#[cfg(target_os = "macos")]
impl FsWatcher {
    #[must_use]
    pub(crate) const fn from_macos(inner: crate::macos::fsevents::MacFsWatcher) -> Self {
        Self { _inner: inner }
    }
}

impl fmt::Debug for FsWatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FsWatcher").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn assert_send<T: Send>() {}

    #[test]
    fn fs_watcher_is_send_and_cursor_defaults_to_zero() {
        assert_send::<FsWatcher>();
        let cursor = FsEventCursor::default();
        assert_eq!(cursor.event_id, 0);
        assert_eq!(cursor.stream_uuid, [0; 16]);
    }
}
