use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;
use sektor_core::{
    BloatFinding, CoreError, LargestFileEntry, ScanTree, detect_bloat, find_largest_files,
};
use sektor_infra::{ScanEvent, start_scan};
use sektor_platform::{FsEventCursor, check_full_disk_access, list_apfs_snapshots, list_volumes};

use crate::pro_state::{LARGEST_LIMIT, LARGEST_MIN_BYTES};

use crate::state::{ActiveSection, ScanProgress, build_direct_entries, estimate_expected_bytes};
use crate::workspace_actions::{load_timeline_blocking, spawn_timeline_apply};
use crate::workspace_view::WorkspaceView;

impl WorkspaceView {
    /// Rescans the currently loaded root, last configured root, or opens the folder picker.
    pub fn rescan_active(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(tree) = &self.tree {
            self.start_scan_path(tree.root_path.clone(), cx);
        } else if let Some(last) = self.config.last_root.clone() {
            self.start_scan_path(PathBuf::from(last), cx);
        } else {
            self.choose_folder_and_scan(cx);
        }
    }

    /// Starts an asynchronous filesystem scan for `root`, canceling any in-flight scan.
    pub(crate) fn start_scan_path(&mut self, root: PathBuf, cx: &mut Context<'_, Self>) {
        if let Some(prev) = self.active_scan.take() {
            prev.cancel();
        }
        self.stop_live_watcher();
        self.pro.reset_for_root_switch();
        self.scan_seq = self.scan_seq.wrapping_add(1);
        let seq = self.scan_seq;
        self.section = ActiveSection::Explorer;
        let expected_bytes = estimate_expected_bytes(&root, &self.volumes, &self.timeline.history);
        self.scan_progress = Some(ScanProgress::new(root.clone(), expected_bytes));

        let handle = start_scan(root, &self.runtime);
        let rx = handle.rx.clone();
        let runtime = self.runtime.clone();
        self.active_scan = Some(handle);
        cx.notify();

        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                match event {
                    ScanEvent::Progress {
                        files_scanned,
                        dirs_scanned,
                        bytes_scanned,
                        progress_ratio,
                        current_path,
                    } => {
                        let _ = this.update(cx, |view, cx| {
                            if view.scan_seq == seq
                                && let Some(p) = &mut view.scan_progress
                            {
                                p.apply_event(
                                    files_scanned,
                                    dirs_scanned,
                                    bytes_scanned,
                                    progress_ratio,
                                    current_path,
                                );
                                cx.notify();
                            }
                        });
                    }
                    ScanEvent::Completed {
                        tree: arc_tree,
                        cursor,
                    } => {
                        let current = this
                            .update(cx, |view, cx| {
                                if view.scan_seq != seq {
                                    return false;
                                }
                                if let Some(p) = &mut view.scan_progress {
                                    p.mark_finalizing();
                                    cx.notify();
                                }
                                true
                            })
                            .unwrap_or(false);
                        if !current {
                            break;
                        }
                        let (btx, brx) = async_channel::bounded(1);
                        runtime.spawn_blocking(move || {
                            let findings = detect_bloat(&arc_tree);
                            let largest =
                                find_largest_files(&arc_tree, LARGEST_MIN_BYTES, LARGEST_LIMIT);
                            let _ = btx.send_blocking((arc_tree, cursor, findings, largest));
                        });
                        match brx.recv().await {
                            Ok((arc_tree, cursor, findings, largest)) => {
                                let _ = this.update(cx, |v, cx| {
                                    v.finish_scan(seq, arc_tree, cursor, findings, largest, cx);
                                });
                            }
                            Err(_) => {
                                let _ = this.update(cx, |v, cx| v.clear_failed_scan(seq, None, cx));
                            }
                        }
                        break;
                    }
                    ScanEvent::Failed(err) => {
                        let _ = this.update(cx, |v, cx| v.clear_failed_scan(seq, Some(err), cx));
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn clear_failed_scan(&mut self, seq: u64, err: Option<CoreError>, cx: &mut Context<'_, Self>) {
        if self.scan_seq != seq {
            return;
        }
        self.active_scan = None;
        self.scan_progress = None;
        if let Some(err) = err
            && !matches!(err, CoreError::Canceled)
        {
            self.show_toast(err.to_string(), true, cx);
        }
        cx.notify();
    }

    /// Cancels the active background scan if one is running.
    pub(crate) fn cancel_scan(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(handle) = self.active_scan.take() {
            handle.cancel();
        }
        self.scan_seq = self.scan_seq.wrapping_add(1);
        self.scan_progress = None;
        cx.notify();
    }

    fn finish_scan(
        &mut self,
        seq: u64,
        arc_tree: Arc<ScanTree>,
        cursor: Option<FsEventCursor>,
        findings: Vec<BloatFinding>,
        largest: Vec<LargestFileEntry>,
        cx: &mut Context<'_, Self>,
    ) {
        if self.scan_seq != seq {
            return;
        }
        self.active_scan = None;
        self.scan_progress = None;
        self.tree_seq = self.tree_seq.wrapping_add(1);
        self.collector.clear();
        self.collector_expanded = false;
        self.selected_bloat.clear();
        self.hovered_node = None;
        self.pro.reset_for_new_tree(largest);
        self.clear_search_query(cx);

        let root_id = arc_tree.root_id();
        let root_str = arc_tree.root_path.to_string_lossy().into_owned();
        self.focused_node = root_id;
        self.bloat_findings = findings;
        self.visible_entries = build_direct_entries(&arc_tree, root_id);
        self.tree = Some(Arc::clone(&arc_tree));
        self.sync_visuals(cx);

        self.config.last_root = Some(root_str.clone());
        self.save_config_async();
        self.live.latest_cursor = cursor;
        self.persist_index_now(Arc::clone(&arc_tree), cursor, false);
        self.start_live_watcher_for(arc_tree.root_path.clone(), cursor, cx);
        cx.notify();

        self.timeline_seq = self.timeline_seq.wrapping_add(1);
        let timeline_seq = self.timeline_seq;
        let db = self.db.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            if let Err(err) = db.save_scan(&arc_tree) {
                tracing::warn!(%err, "failed to persist scan to sqlite");
            }
            let _ = tx.send_blocking(load_timeline_blocking(&db, Some(&root_str)));
        });
        spawn_timeline_apply(rx, timeline_seq, cx);
    }

    /// Refreshes mounted volumes, Full Disk Access status, and APFS snapshots off-thread.
    pub(crate) fn load_system_info(&mut self, cx: &mut Context<'_, Self>) {
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let volumes = list_volumes();
            let fda = check_full_disk_access();
            let snaps = list_apfs_snapshots(Path::new("/"));
            let _ = tx.send_blocking((volumes, fda, snaps));
        });
        cx.spawn(async move |this, cx| {
            if let Ok((volumes, fda, snaps)) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.volumes = volumes;
                    view.fda_status = fda;
                    view.pro.apfs_snapshots = snaps;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Loads scan history and latest root growth diff from `SQLite` off the UI thread.
    pub(crate) fn refresh_timeline(
        &mut self,
        preferred_root: Option<String>,
        cx: &mut Context<'_, Self>,
    ) {
        self.timeline_seq = self.timeline_seq.wrapping_add(1);
        let timeline_seq = self.timeline_seq;
        let db = self.db.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(load_timeline_blocking(&db, preferred_root.as_deref()));
        });
        spawn_timeline_apply(rx, timeline_seq, cx);
    }
}
