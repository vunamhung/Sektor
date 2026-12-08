use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use sektor_core::{CoreError, IndexMeta, ScanTree, VolumeInfo, pack_tree};
use sektor_platform::{FsEventCursor, current_fsevent_cursor, volume_for_path};

use crate::runtime::AsyncRuntime;
use crate::scanner_context::WalkContext;
use crate::scanner_walker::walk_root;

const EVENT_CHANNEL_CAPACITY: usize = 64;
const WORKER_STACK_BYTES: usize = 4 * 1024 * 1024;

/// Streaming progress and completion events emitted by a background filesystem scan.
#[derive(Debug, Clone)]
pub enum ScanEvent {
    Progress {
        files_scanned: u64,
        dirs_scanned: u64,
        bytes_scanned: u64,
        /// Monotonic tree-traversal completion fraction in `0.0..=1.0`.
        progress_ratio: f32,
        current_path: String,
    },
    Completed {
        tree: Arc<ScanTree>,
        cursor: Option<FsEventCursor>,
    },
    Failed(CoreError),
}

/// Handle to a running background scan supporting cancellation and event streaming.
#[derive(Debug, Clone)]
pub struct ScanHandle {
    cancel: Arc<AtomicBool>,
    pub rx: async_channel::Receiver<ScanEvent>,
}

impl ScanHandle {
    /// Signals the background scan to stop as soon as possible.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Starts an asynchronous filesystem scan on `runtime` and returns a [`ScanHandle`].
#[must_use]
pub fn start_scan(root: PathBuf, runtime: &AsyncRuntime) -> ScanHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = async_channel::bounded(EVENT_CHANNEL_CAPACITY);
    let cancel_bg = Arc::clone(&cancel);

    runtime.spawn_blocking(move || {
        let terminal = match scan_blocking_with_cursor(&root, &cancel_bg, Some(&tx)) {
            Ok((tree, cursor)) => ScanEvent::Completed {
                tree: Arc::new(tree),
                cursor,
            },
            Err(err) => ScanEvent::Failed(err),
        };
        let _ = tx.send_blocking(terminal);
    });

    ScanHandle { cancel, rx }
}

/// Synchronously scans `root` using a bounded parallel thread pool and packs a [`ScanTree`].
pub fn scan_blocking(
    root: &Path,
    cancel: &AtomicBool,
    progress_tx: Option<&async_channel::Sender<ScanEvent>>,
) -> Result<ScanTree, CoreError> {
    scan_blocking_with_cursor(root, cancel, progress_tx).map(|(tree, _)| tree)
}

/// Synchronously scans `root` and captures the pre-scan OS event cursor when available.
pub fn scan_blocking_with_cursor(
    root: &Path,
    cancel: &AtomicBool,
    progress_tx: Option<&async_channel::Sender<ScanEvent>>,
) -> Result<(ScanTree, Option<FsEventCursor>), CoreError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CoreError::Canceled);
    }

    let started = Instant::now();
    let (root_path, root_modified) = validate_and_resolve_root(root)?;
    let cursor = current_fsevent_cursor(&root_path);
    let pool = build_scan_pool()?;

    let ctx = WalkContext::new(&root_path, cancel, progress_tx);
    let raw_root = pool.install(|| walk_root(&ctx, &root_path, root_modified))?;

    if cancel.load(Ordering::Relaxed) {
        return Err(CoreError::Canceled);
    }

    let stats = ctx.snapshot_stats();
    let mut tree = pack_tree(root_path, raw_root, stats);
    attach_volume_stats(&mut tree);
    tree.stats.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    // For huge trees that scan for multiple seconds, advance the saved cursor to scan completion
    // so starting the live watcher does not immediately replay minutes of background cache noise.
    let final_cursor = if tree.nodes.len() > 50_000 {
        current_fsevent_cursor(&tree.root_path).or(cursor)
    } else {
        cursor
    };
    Ok((tree, final_cursor))
}

/// Builds persistence metadata stamped with the current Unix epoch and optional event cursor.
#[must_use]
pub fn make_index_meta(cursor: Option<FsEventCursor>) -> IndexMeta {
    let saved_at_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0);
    let cursor = cursor.unwrap_or_default();
    IndexMeta {
        saved_at_epoch,
        fsevent_id: cursor.event_id,
        stream_uuid: cursor.stream_uuid,
    }
}

pub(crate) fn build_scan_pool() -> Result<rayon::ThreadPool, CoreError> {
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get().clamp(4, 12));
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .stack_size(WORKER_STACK_BYTES)
        .thread_name(|idx| format!("sektor-scan-{idx}"))
        .build()
        .map_err(|err| CoreError::Scan(format!("failed to create scan thread pool: {err}")))
}

fn validate_and_resolve_root(root: &Path) -> Result<(PathBuf, i64), CoreError> {
    let meta = std::fs::metadata(root).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            CoreError::NotFound(format!("scan target does not exist: {}", root.display()))
        } else {
            CoreError::Scan(format!(
                "failed to inspect scan target {}: {err}",
                root.display()
            ))
        }
    })?;
    if !meta.is_dir() {
        return Err(CoreError::Validation(format!(
            "scan target is not a directory: {}",
            root.display()
        )));
    }
    let modified_epoch = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0);
    let resolved = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    Ok((resolved, modified_epoch))
}

pub(crate) fn attach_volume_stats(tree: &mut ScanTree) {
    let Some(vol) = volume_for_path(&tree.root_path) else {
        return;
    };
    apply_volume_info(tree, &vol);
}

fn apply_volume_info(tree: &mut ScanTree, vol: &VolumeInfo) {
    tree.stats.volume_total_bytes = Some(vol.total_bytes);
    tree.stats.volume_free_bytes = Some(vol.available_bytes);
    tree.stats.purgeable_bytes = vol.purgeable_bytes;
    if tree.root_path == vol.mount_point {
        if tree.stats.total_physical_bytes > vol.used_bytes {
            tree.stats.clone_overlap_bytes = Some(tree.stats.total_physical_bytes - vol.used_bytes);
            tree.stats.hidden_space_bytes = Some(0);
        } else {
            tree.stats.hidden_space_bytes = Some(vol.used_bytes - tree.stats.total_physical_bytes);
            tree.stats.clone_overlap_bytes = None;
        }
    }
}

#[cfg(test)]
#[path = "scanner_tests.rs"]
mod tests;
