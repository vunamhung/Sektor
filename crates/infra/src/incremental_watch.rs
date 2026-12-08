use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use sektor_platform::{FsWatchBatch, FsWatcher, start_fs_watcher};

use crate::incremental_plan::MAX_PATCH_DIRS;

const MAX_ACCUMULATED_DIRS: usize = MAX_PATCH_DIRS * 2;

/// Cloneable async receiver draining coalesced batches from a [`LiveWatchHandle`].
#[derive(Debug, Clone)]
pub struct LiveWatchReceiver {
    acc: Arc<Mutex<FsWatchBatch>>,
    wakeup_rx: async_channel::Receiver<()>,
}

impl LiveWatchReceiver {
    /// Awaits and drains the next coalesced filesystem change batch, or returns `None` on close.
    pub async fn recv_batch(&self) -> Option<FsWatchBatch> {
        loop {
            self.wakeup_rx.recv().await.ok()?;
            let batch = std::mem::replace(&mut *self.acc.lock(), empty_batch());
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
    let acc = Arc::new(Mutex::new(empty_batch()));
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

const fn empty_batch() -> FsWatchBatch {
    FsWatchBatch {
        dirs: Vec::new(),
        latest_event_id: 0,
        rescan_required: false,
    }
}

fn merge_watch_batch(acc: &mut FsWatchBatch, batch: FsWatchBatch) {
    acc.latest_event_id = acc.latest_event_id.max(batch.latest_event_id);
    if batch.rescan_required {
        acc.rescan_required = true;
        acc.dirs.clear();
    } else if !acc.rescan_required {
        if acc.dirs.len().saturating_add(batch.dirs.len()) > MAX_ACCUMULATED_DIRS {
            acc.rescan_required = true;
            acc.dirs.clear();
        } else {
            acc.dirs.extend(batch.dirs);
        }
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
    fn test_merge_watch_batch_coalesces_and_caps_memory_with_rescan() {
        let mut acc = empty_batch();
        merge_watch_batch(
            &mut acc,
            FsWatchBatch {
                dirs: (0..MAX_ACCUMULATED_DIRS).map(dirty).collect(),
                latest_event_id: 100,
                rescan_required: false,
            },
        );
        assert!(!acc.rescan_required);
        assert_eq!(acc.dirs.len(), MAX_ACCUMULATED_DIRS);
        assert_eq!(acc.latest_event_id, 100);

        merge_watch_batch(
            &mut acc,
            FsWatchBatch {
                dirs: vec![dirty(999)],
                latest_event_id: 150,
                rescan_required: false,
            },
        );
        assert!(acc.rescan_required);
        assert_eq!(acc.dirs, Vec::new());
        assert_eq!(acc.latest_event_id, 150);

        merge_watch_batch(
            &mut acc,
            FsWatchBatch {
                dirs: vec![dirty(1000)],
                latest_event_id: 200,
                rescan_required: false,
            },
        );
        assert!(acc.rescan_required);
        assert_eq!(acc.dirs, Vec::new());
        assert_eq!(acc.latest_event_id, 200);
    }

    #[test]
    fn test_live_watch_receiver_drains_coalesced_batches_and_closes() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .expect("build runtime");
        rt.block_on(async {
            let acc = Arc::new(Mutex::new(empty_batch()));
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
