use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_channel::Receiver;
use gpui::Context;
use sektor_core::{BloatFinding, CoreError, ScanTree, detect_bloat};
use sektor_infra::{Database, ScanEvent, start_scan};
use sektor_platform::{check_full_disk_access, list_apfs_snapshots, list_volumes};

use crate::state::{ActiveSection, ScanProgress, TimelineState, build_direct_entries};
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
        self.scan_seq = self.scan_seq.wrapping_add(1);
        let seq = self.scan_seq;
        self.section = ActiveSection::Explorer;
        self.scan_progress = Some(ScanProgress {
            root: root.clone(),
            files: 0,
            dirs: 0,
            bytes: 0,
            current_path: String::new(),
        });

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
                        current_path,
                    } => {
                        let _ = this.update(cx, |view, cx| {
                            if view.scan_seq == seq
                                && let Some(p) = &mut view.scan_progress
                            {
                                p.files = files_scanned;
                                p.dirs = dirs_scanned;
                                p.bytes = bytes_scanned;
                                p.current_path = current_path;
                                cx.notify();
                            }
                        });
                    }
                    ScanEvent::Completed(arc_tree) => {
                        let (btx, brx) = async_channel::bounded(1);
                        runtime.spawn_blocking(move || {
                            let findings = detect_bloat(&arc_tree);
                            let _ = btx.send_blocking((arc_tree, findings));
                        });
                        match brx.recv().await {
                            Ok((arc_tree, findings)) => {
                                let _ = this.update(cx, |view, cx| {
                                    view.finish_scan(seq, arc_tree, findings, cx);
                                });
                            }
                            Err(_) => {
                                let _ = this.update(cx, |view, cx| {
                                    if view.scan_seq == seq {
                                        view.active_scan = None;
                                        view.scan_progress = None;
                                        cx.notify();
                                    }
                                });
                            }
                        }
                        break;
                    }
                    ScanEvent::Failed(err) => {
                        let _ = this.update(cx, |view, cx| {
                            if view.scan_seq == seq {
                                view.active_scan = None;
                                view.scan_progress = None;
                                if !matches!(err, CoreError::Canceled) {
                                    view.show_toast(err.to_string(), true, cx);
                                }
                                cx.notify();
                            }
                        });
                        break;
                    }
                }
            }
        })
        .detach();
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
        findings: Vec<BloatFinding>,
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

    /// Refreshes mounted volumes, Full Disk Access status, and APFS snapshot count off-thread.
    pub(crate) fn load_system_info(&mut self, cx: &mut Context<'_, Self>) {
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let volumes = list_volumes();
            let fda = check_full_disk_access();
            let snaps = list_apfs_snapshots(Path::new("/")).len();
            let _ = tx.send_blocking((volumes, fda, snaps));
        });
        cx.spawn(async move |this, cx| {
            if let Ok((volumes, fda, snaps)) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.volumes = volumes;
                    view.fda_status = fda;
                    view.apfs_snapshot_count = snaps;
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

fn spawn_timeline_apply(
    rx: Receiver<TimelineState>,
    timeline_seq: u64,
    cx: &mut Context<'_, WorkspaceView>,
) {
    cx.spawn(async move |this, cx| {
        if let Ok(timeline) = rx.recv().await {
            let _ = this.update(cx, |view, cx| {
                if view.timeline_seq == timeline_seq {
                    view.timeline = timeline;
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

fn load_timeline_blocking(db: &Database, preferred_root: Option<&str>) -> TimelineState {
    let history = db.list_scans(None, 50).unwrap_or_else(|err| {
        tracing::warn!(%err, "failed to load scan history");
        Vec::new()
    });
    let diff_root = preferred_root
        .map(str::to_owned)
        .or_else(|| history.first().map(|s| s.root_path.clone()));
    let (prev_scan, curr_scan, deltas) = match diff_root
        .as_deref()
        .and_then(|root| db.latest_diff_for_root(root).transpose())
    {
        Some(Ok((prev, curr, deltas))) => (Some(prev), Some(curr), deltas),
        Some(Err(err)) => {
            tracing::warn!(%err, "failed to compute scan diff");
            (None, None, Vec::new())
        }
        None => (None, None, Vec::new()),
    };
    TimelineState {
        history,
        prev_scan,
        curr_scan,
        deltas,
    }
}
