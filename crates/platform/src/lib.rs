//! Platform-specific filesystem scanning, volume enumeration, and OS actions.

mod actions;
mod delete;
mod fallback;
mod fsevents_types;
#[cfg(target_os = "macos")]
mod macos;

use std::path::{Path, PathBuf};

use sektor_core::{ApfsSnapshotInfo, CoreError, FullDiskAccessStatus, NodeKind, VolumeInfo};

pub use actions::{
    empty_trash, move_to_trash, open_full_disk_access_settings, open_in_terminal,
    pick_folder_dialog, preview_quick_look, reveal_in_file_manager,
};
pub use delete::delete_permanently;
pub use fsevents_types::{FsDirtyDir, FsEventCursor, FsReplayResult, FsWatchBatch, FsWatcher};

/// Metadata for a single directory entry returned by [`read_dir_entries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntryMeta {
    pub name: String,
    pub kind: NodeKind,
    pub physical_size: u64,
    pub logical_size: u64,
    pub modified_epoch: i64,
    pub dev: u64,
    pub inode: u64,
    pub link_count: u32,
    pub cloud_dataless: bool,
}

/// Reads direct child entries of `path` with full filesystem metadata.
///
/// On macOS this uses `getattrlistbulk(2)` to fetch all attributes in bulk and falls
/// back to `std::fs::read_dir` when a filesystem returns `ENOTSUP`.
pub fn read_dir_entries(path: &Path) -> Result<Vec<DirEntryMeta>, CoreError> {
    #[cfg(target_os = "macos")]
    {
        macos::scanner::read_dir_entries(path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        fallback::read_dir_entries(path)
    }
}

/// Returns `true` when `err` represents a filesystem permission denial (`EACCES` / `EPERM`).
#[must_use]
pub fn is_permission_error(err: &CoreError) -> bool {
    match err {
        CoreError::Platform(msg) => msg.to_ascii_lowercase().contains("permission denied"),
        _ => false,
    }
}

/// Returns the device identifier (`st_dev`) for `path` (or `0` on non-Unix platforms).
pub fn stat_dev(path: &Path) -> Result<u64, CoreError> {
    fallback::stat_dev(path)
}

/// Lists user-relevant mounted filesystem volumes.
#[must_use]
pub fn list_volumes() -> Vec<VolumeInfo> {
    #[cfg(target_os = "macos")]
    {
        macos::volumes::list_volumes()
    }
    #[cfg(not(target_os = "macos"))]
    {
        fallback::list_volumes()
    }
}

/// Finds the most specific mounted volume containing `path`.
#[must_use]
pub fn volume_for_path(path: &Path) -> Option<VolumeInfo> {
    let resolved = resolve_volume_lookup_path(path);
    list_volumes()
        .into_iter()
        .filter(|vol| resolved.starts_with(&vol.mount_point))
        .max_by_key(|vol| vol.mount_point.components().count())
}

/// Returns macOS firmlink virtual mount paths parsed from `/usr/share/firmlinks`.
///
/// Always empty on non-macOS platforms.
#[must_use]
pub fn macos_firmlinks() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        macos::apfs::macos_firmlinks()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// Returns the `st_dev` identifier of `/System/Volumes/Data` on macOS, if mounted.
#[must_use]
pub fn macos_data_volume_dev() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        macos::apfs::macos_data_volume_dev()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Lists local APFS snapshots on `volume_path` (macOS only; empty elsewhere or on error).
#[must_use]
pub fn list_apfs_snapshots(volume_path: &Path) -> Vec<ApfsSnapshotInfo> {
    #[cfg(target_os = "macos")]
    {
        macos::apfs::list_apfs_snapshots(volume_path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = volume_path;
        Vec::new()
    }
}

/// Deletes local APFS Time Machine snapshots matching `date_or_name` (macOS only).
///
/// Accepts either a raw `YYYY-MM-DD-HHMMSS` timestamp or a full Time Machine snapshot name
/// such as `com.apple.TimeMachine.2026-12-08-143022.local`.
pub fn delete_apfs_snapshot(date_or_name: &str) -> Result<(), CoreError> {
    #[cfg(target_os = "macos")]
    {
        macos::apfs::delete_apfs_snapshot(date_or_name)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = date_or_name;
        Err(CoreError::Platform(
            "APFS snapshots are only supported on macOS".to_owned(),
        ))
    }
}

/// Checks macOS Full Disk Access via a non-destructive probe.
#[must_use]
pub fn check_full_disk_access() -> FullDiskAccessStatus {
    #[cfg(target_os = "macos")]
    {
        macos::apfs::check_full_disk_access()
    }
    #[cfg(not(target_os = "macos"))]
    {
        FullDiskAccessStatus::NotApplicable
    }
}

/// Captures the current OS filesystem event cursor for `root` (macOS `FSEvents` only).
#[must_use]
pub fn current_fsevent_cursor(root: &Path) -> Option<FsEventCursor> {
    #[cfg(target_os = "macos")]
    {
        macos::fsevents::current_fsevent_cursor(root)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = root;
        None
    }
}

/// Replays historical filesystem changes under `root` since `since` (macOS `FSEvents` only).
#[must_use]
pub fn collect_fsevents_since(root: &Path, since: FsEventCursor) -> FsReplayResult {
    #[cfg(target_os = "macos")]
    {
        macos::fsevents::collect_fsevents_since(root, since)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (root, since);
        FsReplayResult::Unavailable
    }
}

/// Starts a live OS filesystem watcher under `root`, invoking `on_batch` on changes.
///
/// Returns `None` on platforms without native watcher support or if stream creation fails.
#[must_use]
#[cfg_attr(not(target_os = "macos"), allow(clippy::needless_pass_by_value))]
pub fn start_fs_watcher(
    root: &Path,
    since_event_id: Option<u64>,
    on_batch: impl Fn(FsWatchBatch) + Send + Sync + 'static,
) -> Option<FsWatcher> {
    #[cfg(target_os = "macos")]
    {
        macos::fsevents::start_fs_watcher(root, since_event_id, Box::new(on_batch))
            .map(FsWatcher::from_macos)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (root, since_event_id, on_batch);
        None
    }
}

fn resolve_volume_lookup_path(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    if path.is_relative()
        && let Ok(cwd) = std::env::current_dir()
    {
        return cwd.join(path);
    }
    path.to_path_buf()
}

#[cfg(test)]
mod actions_tests;
#[cfg(test)]
mod tests;
