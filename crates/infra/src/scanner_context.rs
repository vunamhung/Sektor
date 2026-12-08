use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use sektor_core::{NodeKind, RawTreeNode, ScanStats};
use sektor_platform::DirEntryMeta;

use crate::scanner::ScanEvent;
use crate::scanner_guards::{HardlinkTable, MountGuard};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);
pub(crate) const PROGRESS_SCALE: u64 = 1_000_000;

#[derive(Default)]
struct ScanCounters {
    files: AtomicU64,
    dirs: AtomicU64,
    bytes: AtomicU64,
    progress_ppm: AtomicU64,
    permission_denied: AtomicU64,
    hardlink_deduped: AtomicU64,
    hardlink_saved: AtomicU64,
}

/// Shared concurrent traversal state: mount guard, cancellation, throttled progress, and dedup.
pub(crate) struct WalkContext<'a> {
    guard: MountGuard,
    cancel: &'a AtomicBool,
    progress_tx: Option<&'a async_channel::Sender<ScanEvent>>,
    last_progress: Mutex<Instant>,
    counters: ScanCounters,
    hardlinks: HardlinkTable,
}

impl<'a> WalkContext<'a> {
    pub(crate) fn new(
        root_path: &Path,
        cancel: &'a AtomicBool,
        progress_tx: Option<&'a async_channel::Sender<ScanEvent>>,
    ) -> Self {
        let initial_tick = Instant::now()
            .checked_sub(PROGRESS_INTERVAL)
            .unwrap_or_else(Instant::now);
        Self {
            guard: MountGuard::for_root(root_path),
            cancel,
            progress_tx,
            last_progress: Mutex::new(initial_tick),
            counters: ScanCounters::default(),
            hardlinks: HardlinkTable::new(),
        }
    }

    pub(crate) fn is_canceled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub(crate) fn should_descend(
        &self,
        child_path: &Path,
        child_dev: u64,
        in_firmlink: bool,
    ) -> (bool, bool) {
        self.guard
            .should_descend(child_path, child_dev, in_firmlink)
    }

    pub(crate) fn allows_entry_dev(&self, dir_path: &Path, dev: u64, in_firmlink: bool) -> bool {
        self.guard.allows_entry_dev(dir_path, dev, in_firmlink)
    }

    pub(crate) fn is_inside_firmlink(&self, abs_path: &Path) -> bool {
        self.guard.is_inside_firmlink(abs_path)
    }

    pub(crate) fn record_dir(&self, current_path: &Path) {
        self.counters.dirs.fetch_add(1, Ordering::Relaxed);
        self.maybe_emit_progress(current_path);
    }

    pub(crate) fn complete_weight(&self, weight: u64) {
        if weight > 0 {
            self.counters
                .progress_ppm
                .fetch_add(weight, Ordering::Relaxed);
        }
    }

    pub(crate) fn progress_ratio(&self) -> f32 {
        let ppm = self
            .counters
            .progress_ppm
            .load(Ordering::Relaxed)
            .min(PROGRESS_SCALE);
        ppm as f32 / PROGRESS_SCALE as f32
    }

    pub(crate) fn record_permission_denied_dir(&self) {
        self.counters.dirs.fetch_add(1, Ordering::Relaxed);
        self.counters
            .permission_denied
            .fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn maybe_emit_progress(&self, current_path: &Path) {
        let Some(tx) = self.progress_tx else {
            return;
        };
        let Some(mut last) = self.last_progress.try_lock() else {
            return;
        };
        let now = Instant::now();
        if now.duration_since(*last) < PROGRESS_INTERVAL {
            return;
        }
        *last = now;
        drop(last);

        if tx
            .capacity()
            .is_some_and(|cap| cap > 1 && tx.len() >= cap - 1)
        {
            return;
        }
        let _ = tx.try_send(ScanEvent::Progress {
            files_scanned: self.counters.files.load(Ordering::Relaxed),
            dirs_scanned: self.counters.dirs.load(Ordering::Relaxed),
            bytes_scanned: self.counters.bytes.load(Ordering::Relaxed),
            progress_ratio: self.progress_ratio(),
            current_path: current_path.to_string_lossy().into_owned(),
        });
    }

    pub(crate) fn record_leaf(&self, entry: DirEntryMeta) -> RawTreeNode {
        let physical_size = if entry.link_count > 1
            && entry.inode != 0
            && self.hardlinks.is_duplicate(entry.dev, entry.inode)
        {
            self.counters
                .hardlink_deduped
                .fetch_add(1, Ordering::Relaxed);
            self.counters
                .hardlink_saved
                .fetch_add(entry.physical_size, Ordering::Relaxed);
            0
        } else {
            entry.physical_size
        };

        if entry.kind == NodeKind::File {
            self.counters.files.fetch_add(1, Ordering::Relaxed);
        }
        if physical_size > 0 {
            self.counters
                .bytes
                .fetch_add(physical_size, Ordering::Relaxed);
        }

        RawTreeNode {
            name: entry.name,
            kind: entry.kind,
            physical_size,
            logical_size: entry.logical_size,
            modified_epoch: entry.modified_epoch,
            permission_denied: false,
            cloud_dataless: entry.cloud_dataless,
            children: Vec::new(),
        }
    }

    pub(crate) fn snapshot_stats(&self) -> ScanStats {
        ScanStats {
            permission_denied_count: self.counters.permission_denied.load(Ordering::Relaxed),
            hardlink_deduped_count: self.counters.hardlink_deduped.load(Ordering::Relaxed),
            hardlink_saved_bytes: self.counters.hardlink_saved.load(Ordering::Relaxed),
            ..ScanStats::default()
        }
    }
}
