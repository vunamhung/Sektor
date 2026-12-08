use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;
use sektor_core::ScanTree;
use sektor_infra::{DirtyPreview, preview_dirty_dirs, start_live_watcher};
use sektor_platform::{FsEventCursor, FsWatchBatch};

use crate::live_state::LiveSyncStatus;
use crate::live_sync_worker::{LivePatchOutcome, PatchPayload, run_live_patch_blocking};
use crate::workspace_view::WorkspaceView;

const AUTO_RESCAN_NODE_LIMIT: usize = 50_000;

enum WatchTick {
    Stop,
    Skip,
    Patch {
        tree: Arc<ScanTree>,
        tree_seq: u64,
        ignores: Vec<PathBuf>,
    },
}

impl WorkspaceView {
    /// Starts a live OS filesystem watcher for `root` and applies coalesced delta batches.
    pub(crate) fn start_live_watcher_for(
        &mut self,
        root: PathBuf,
        cursor: Option<FsEventCursor>,
        cx: &mut Context<'_, Self>,
    ) {
        self.live.watch_seq = self.live.watch_seq.wrapping_add(1);
        let watch_seq = self.live.watch_seq;
        self.live.watcher = None;
        self.live.needs_resync = false;

        let since_id = cursor.filter(|c| c.event_id > 0).map(|c| c.event_id);
        let Some(handle) = start_live_watcher(&root, since_id) else {
            if matches!(self.live.status, LiveSyncStatus::HydratedSyncing) {
                self.live.status = LiveSyncStatus::Cached;
                cx.notify();
            }
            return;
        };
        let rx = handle.receiver();
        self.live.watcher = Some(handle);
        if !matches!(self.live.status, LiveSyncStatus::Live { .. }) {
            self.live.status = LiveSyncStatus::Live {
                detail: "Up to date".to_owned(),
            };
        }
        cx.notify();

        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            while let Some(batch) = rx.recv_batch().await {
                let tick = this
                    .update(cx, |view, cx| {
                        view.prepare_watch_tick(watch_seq, &root, &batch, cx)
                    })
                    .unwrap_or(WatchTick::Stop);
                let (tree, expected_tree_seq, ignores) = match tick {
                    WatchTick::Stop => break,
                    WatchTick::Skip => continue,
                    WatchTick::Patch {
                        tree,
                        tree_seq,
                        ignores,
                    } => (tree, tree_seq, ignores),
                };

                let dirs = batch.dirs;
                let (ptx, prx) = async_channel::bounded(1);
                runtime.spawn_blocking(move || {
                    let _ = ptx.send_blocking(run_live_patch_blocking(&tree, &dirs, &ignores));
                });
                let Ok(outcome) = prx.recv().await else {
                    break;
                };
                let stop = this
                    .update(cx, |view, cx| {
                        view.finish_watch_patch(
                            watch_seq,
                            expected_tree_seq,
                            &root,
                            batch.latest_event_id,
                            outcome,
                            cx,
                        )
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
        })
        .detach();
    }

    /// Restarts the live watcher from the last committed cursor when batches were skipped.
    pub(crate) fn flush_pending_resync(&mut self, cx: &mut Context<'_, Self>) {
        if !self.live.needs_resync || self.trashing || self.active_scan.is_some() {
            return;
        }
        self.live.needs_resync = false;
        if let Some(root) = self.tree.as_ref().map(|t| t.root_path.clone()) {
            self.start_live_watcher_for(root, self.live.latest_cursor, cx);
        }
    }

    fn prepare_watch_tick(
        &mut self,
        watch_seq: u64,
        root: &Path,
        batch: &FsWatchBatch,
        cx: &mut Context<'_, Self>,
    ) -> WatchTick {
        if self.live.watch_seq != watch_seq {
            return WatchTick::Stop;
        }
        if self.active_scan.is_some() {
            return WatchTick::Skip;
        }
        if self.trashing {
            self.live.needs_resync = true;
            return WatchTick::Skip;
        }
        if batch.rescan_required {
            self.handle_watch_rescan(root, "OS journal requested full rescan", cx);
            return WatchTick::Stop;
        }
        let Some(tree) = self.tree.clone() else {
            return WatchTick::Skip;
        };
        match preview_dirty_dirs(root, &batch.dirs, &self.live.ignore_prefixes) {
            DirtyPreview::UpToDate => {
                self.advance_cursor_id(batch.latest_event_id);
                WatchTick::Skip
            }
            DirtyPreview::FullRescan => {
                self.handle_watch_rescan(root, "live delta preview requires full rescan", cx);
                WatchTick::Stop
            }
            DirtyPreview::PatchDirs(dirs) => {
                self.live.status = LiveSyncStatus::Patching { dirs };
                cx.notify();
                WatchTick::Patch {
                    tree,
                    tree_seq: self.tree_seq,
                    ignores: self.live.ignore_prefixes.clone(),
                }
            }
        }
    }

    fn finish_watch_patch(
        &mut self,
        watch_seq: u64,
        expected_tree_seq: u64,
        root: &Path,
        latest_event_id: u64,
        outcome: LivePatchOutcome,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.live.watch_seq != watch_seq {
            return true;
        }
        if self.active_scan.is_some() {
            return false;
        }
        match outcome {
            LivePatchOutcome::Patched {
                tree,
                findings,
                summary,
            } => {
                if self.tree_seq == expected_tree_seq && !self.trashing {
                    self.advance_cursor_id(latest_event_id);
                    let payload = PatchPayload {
                        tree,
                        findings,
                        cursor: self.live.latest_cursor,
                        summary,
                    };
                    self.apply_patched_tree(watch_seq, payload, false, cx);
                    false
                } else {
                    self.live.needs_resync = true;
                    self.restore_live_idle(cx);
                    self.flush_pending_resync(cx);
                    self.live.watch_seq != watch_seq
                }
            }
            LivePatchOutcome::UpToDate => {
                if !self.trashing && self.tree_seq == expected_tree_seq {
                    self.advance_cursor_id(latest_event_id);
                }
                self.restore_live_idle(cx);
                false
            }
            LivePatchOutcome::Failed => {
                self.restore_live_idle(cx);
                false
            }
            LivePatchOutcome::FullRescanRequired(reason) => {
                if self.trashing {
                    self.live.needs_resync = true;
                    self.restore_live_idle(cx);
                    return false;
                }
                self.handle_watch_rescan(root, &reason, cx);
                true
            }
        }
    }

    fn handle_watch_rescan(&mut self, root: &Path, reason: &str, cx: &mut Context<'_, Self>) {
        let large_tree = self
            .tree
            .as_ref()
            .is_some_and(|t| t.nodes.len() > AUTO_RESCAN_NODE_LIMIT);
        if large_tree {
            tracing::info!(%reason, root = %root.display(), "large tree out of sync; awaiting user rescan");
            self.live.watcher = None;
            self.live.status = LiveSyncStatus::NeedsRescan;
            cx.notify();
        } else {
            tracing::info!(%reason, root = %root.display(), "live watcher auto-rescanning small tree");
            self.start_scan_path(root.to_path_buf(), cx);
        }
    }

    fn advance_cursor_id(&mut self, latest_event_id: u64) {
        if latest_event_id > 0
            && let Some(cursor) = &mut self.live.latest_cursor
        {
            cursor.event_id = cursor.event_id.max(latest_event_id);
        }
    }

    fn restore_live_idle(&mut self, cx: &mut Context<'_, Self>) {
        if matches!(self.live.status, LiveSyncStatus::Patching { .. }) {
            self.live.status = LiveSyncStatus::Live {
                detail: "Up to date".to_owned(),
            };
            cx.notify();
        }
    }
}
