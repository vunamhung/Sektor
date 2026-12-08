use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use sektor_platform::{FsDirtyDir, FsWatchBatch, FsWatcher, start_fs_watcher};

use crate::incremental_plan::MAX_PATCH_DIRS;

const MAX_ACCUMULATED_DIRS: usize = MAX_PATCH_DIRS * 2;

#[derive(Debug, Default)]
struct WatchAccumulator {
    dirs: HashMap<PathBuf, bool>,
    latest_event_id: u64,
    rescan_required: bool,
}

impl WatchAccumulator {
    fn take_batch(&mut self) -> FsWatchBatch {
        let dirs = self
            .dirs
            .drain()
            .map(|(path, recursive)| FsDirtyDir { path, recursive })
            .collect();
        let latest_event_id = std::mem::take(&mut self.latest_event_id);
        let rescan_required = std::mem::take(&mut self.rescan_required);
        FsWatchBatch {
            dirs,
            latest_event_id,
            rescan_required,
        }
    }
}

/// Cloneable async receiver draining coalesced batches from a [`LiveWatchHandle`].
#[derive(Debug, Clone)]
pub struct LiveWatchReceiver {
    acc: Arc<Mutex<WatchAccumulator>>,
    wakeup_rx: async_channel::Receiver<()>,
}

impl LiveWatchReceiver {
    /// Awaits and drains the next coalesced filesystem change batch, or returns `None` on close.
    pub async fn recv_batch(&self) -> Option<FsWatchBatch> {
        loop {
            self.wakeup_rx.recv().await.ok()?;
            let batch = self.acc.lock().take_batch();
            if !batch.dirs.is_empty() || batch.rescan_required || batch.latest_event_id != 0 {
                return Some(batch);
            }
        }
    }
}

/// Active live OS filesystem watcher backed by a lossless coalescing batch accumulator.
#[derive(Debug)]
pub struct LiveWatchHandle {
    _watcher: Mutex<FsWatcher>,
    rx: LiveWatchReceiver,
}

impl LiveWatchHandle {
    /// Returns a cloneable receiver for draining coalesced batches from a background task.
    #[must_use]
    pub fn receiver(&self) -> LiveWatchReceiver {
        self.rx.clone()
    }

    /// Awaits and drains the next coalesced filesystem change batch, or returns `None` on close.
    pub async fn recv_batch(&self) -> Option<FsWatchBatch> {
        self.rx.recv_batch().await
    }
}

/// Starts a live OS filesystem watcher on `root` forwarding coalesced batches without dropping.
#[must_use]
pub fn start_live_watcher(root: &Path, since_event_id: Option<u64>) -> Option<LiveWatchHandle> {
    let acc = Arc::new(Mutex::new(WatchAccumulator::default()));
    let (wakeup_tx, wakeup_rx) = async_channel::bounded::<()>(1);
    let acc_cb = Arc::clone(&acc);
    let watcher = start_fs_watcher(root, since_event_id, move |batch| {
        {
            let mut guard = acc_cb.lock();
            merge_watch_batch(&mut guard, batch);
        }
        let _ = wakeup_tx.try_send(());
    })?;
    Some(LiveWatchHandle {
        _watcher: Mutex::new(watcher),
        rx: LiveWatchReceiver { acc, wakeup_rx },
    })
}

fn merge_watch_batch(acc: &mut WatchAccumulator, batch: FsWatchBatch) {
    acc.latest_event_id = acc.latest_event_id.max(batch.latest_event_id);
    if batch.rescan_required {
        acc.rescan_required = true;
        acc.dirs.clear();
        return;
    }
    if acc.rescan_required {
        return;
    }
    for dir in batch.dirs {
        if let Some(existing) = acc.dirs.get_mut(&dir.path) {
            *existing |= dir.recursive;
            continue;
        }
        if acc.dirs.len() >= MAX_ACCUMULATED_DIRS {
            acc.rescan_required = true;
            acc.dirs.clear();
            return;
        }
        acc.dirs.insert(dir.path, dir.recursive);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sektor_platform::FsDirtyDir;

    use super::*;

    fn dirty(i: usize) -> FsDirtyDir {
        FsDirtyDir {
            path: PathBuf::from(format!("/ws/dir_{i}")),
            recursive: false,
        }
    }

    #[test]
    fn test_merge_watch_batch_coalesces_duplicates_and_caps_unique_dirs() {
        let mut acc = WatchAccumulator::default();
        merge_watch_batch(
            &mut acc,
            FsWatchBatch {
                dirs: (0..MAX_ACCUMULATED_DIRS).map(dirty).collect(),
                latest_event_id: 100,
                rescan_required: false,
            },
        );
        // Repeated events on already-queued directories must deduplicate, not overflow.
        merge_watch_batch(
            &mut acc,
            FsWatchBatch {
                dirs: vec![dirty(0), dirty(1), dirty(2)],
                latest_event_id: 120,
                rescan_required: false,
            },
        );
        assert!(!acc.rescan_required);
        assert_eq!(acc.dirs.len(), MAX_ACCUMULATED_DIRS);
        assert_eq!(acc.latest_event_id, 120);

        merge_watch_batch(
            &mut acc,
            FsWatchBatch {
                dirs: vec![dirty(MAX_ACCUMULATED_DIRS + 1)],
                latest_event_id: 150,
                rescan_required: false,
            },
        );
        assert!(acc.rescan_required);
        assert!(acc.dirs.is_empty());
        assert_eq!(acc.latest_event_id, 150);
    }

    #[test]
    fn test_live_watch_receiver_drains_coalesced_batches_and_closes() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .expect("build runtime");
        rt.block_on(async {
            let acc = Arc::new(Mutex::new(WatchAccumulator::default()));
            let (wakeup_tx, wakeup_rx) = async_channel::bounded::<()>(1);
            let rx = LiveWatchReceiver {
                acc: Arc::clone(&acc),
                wakeup_rx,
            };

            for idx in 0..4usize {
                let event_id = u64::try_from(idx).expect("idx fits u64") + 10;
                merge_watch_batch(
                    &mut acc.lock(),
                    FsWatchBatch {
                        dirs: vec![dirty(idx)],
                        latest_event_id: event_id,
                        rescan_required: false,
                    },
                );
                let _ = wakeup_tx.try_send(());
            }

            let drained = rx.recv_batch().await.expect("should drain merged batch");
            assert_eq!(drained.dirs.len(), 4);
            assert_eq!(drained.latest_event_id, 13);
            assert!(!drained.rescan_required);

            let _ = wakeup_tx.try_send(());
            drop(wakeup_tx);
            assert!(rx.recv_batch().await.is_none());
        });
    }
}
