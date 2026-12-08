use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::Context;
use sektor_core::ScanTree;
use sektor_infra::make_index_meta;
use sektor_platform::FsEventCursor;

use crate::live_state::{LiveSyncStatus, rebind_collector_items, rebind_focused_node};
use crate::live_sync_worker::{
    CachedTree, CatchupOutcome, PatchPayload, cursor_from_meta, format_patch_detail,
    load_cached_with_bloat, rebind_selected_bloat, run_catchup_blocking,
};
use crate::state::{ActiveSection, build_direct_entries};
use crate::workspace_view::WorkspaceView;

const INDEX_SAVE_DEBOUNCE: Duration = Duration::from_secs(3);

impl WorkspaceView {
    /// Stops any active live watcher, cancels pending debounced index saves, and resets status.
    pub(crate) fn stop_live_watcher(&mut self) {
        self.live.watch_seq = self.live.watch_seq.wrapping_add(1);
        self.live.index_save_seq = self.live.index_save_seq.wrapping_add(1);
        self.live.watcher = None;
        self.live.needs_resync = false;
        self.live.latest_cursor = None;
        self.live.status = LiveSyncStatus::Idle;
    }

    /// Opens `root` instantaneously from binary index cache when available, then syncs via OS events.
    pub(crate) fn open_root_smart(&mut self, root: PathBuf, cx: &mut Context<'_, Self>) {
        self.open_root_with_mode(root, true, cx);
    }

    /// Hydrates `root` on startup only when a valid `.skt` cache exists, without scanning on miss.
    pub(crate) fn auto_hydrate_startup(&mut self, root: PathBuf, cx: &mut Context<'_, Self>) {
        self.open_root_with_mode(root, false, cx);
    }

    fn open_root_with_mode(
        &mut self,
        root: PathBuf,
        allow_auto_scan: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(prev) = self.active_scan.take() {
            prev.cancel();
        }
        self.scan_seq = self.scan_seq.wrapping_add(1);
        self.scan_progress = None;
        self.stop_live_watcher();

        let open_seq = self.live.watch_seq;
        let scan_seq = self.scan_seq;
        if allow_auto_scan {
            self.section = ActiveSection::Explorer;
            cx.notify();
        }

        let store = self.live.index_store.clone();
        let lookup_root = root.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(load_cached_with_bloat(&store, &lookup_root));
        });

        cx.spawn(async move |this, cx| {
            let Ok(cached) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.live.watch_seq != open_seq || view.scan_seq != scan_seq {
                    return;
                }
                if let Some(bundle) = cached {
                    view.hydrate_cached_and_sync(open_seq, bundle, allow_auto_scan, cx);
                } else if allow_auto_scan {
                    view.start_scan_path(root, cx);
                }
            });
        })
        .detach();
    }

    fn hydrate_cached_and_sync(
        &mut self,
        open_seq: u64,
        cached: CachedTree,
        allow_auto_scan: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.tree_seq = self.tree_seq.wrapping_add(1);
        let expected_tree_seq = self.tree_seq;
        self.collector.clear();
        self.collector_expanded = false;
        self.selected_bloat.clear();
        self.hovered_node = None;
        self.clear_search_query(cx);

        let root_id = cached.tree.root_id();
        let root_path = cached.tree.root_path.clone();
        let root_str = root_path.to_string_lossy().into_owned();
        self.focused_node = root_id;
        self.bloat_findings = cached.findings;
        self.visible_entries = build_direct_entries(&cached.tree, root_id);
        self.tree = Some(Arc::clone(&cached.tree));
        self.sync_visuals(cx);

        if self.config.last_root.as_deref() != Some(root_str.as_str()) {
            self.config.last_root = Some(root_str);
            self.save_config_async();
        }

        let since = FsEventCursor {
            event_id: cached.meta.fsevent_id,
            stream_uuid: cached.meta.stream_uuid,
        };
        self.live.latest_cursor = cursor_from_meta(cached.meta);
        self.live.status = LiveSyncStatus::HydratedSyncing;
        cx.notify();

        let ignores = self.live.ignore_prefixes.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(run_catchup_blocking(&cached.tree, since, &ignores));
        });

        cx.spawn(async move |this, cx| {
            let Ok(outcome) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.live.watch_seq != open_seq || view.active_scan.is_some() {
                    return;
                }
                match outcome {
                    CatchupOutcome::UpToDate(cursor) => {
                        view.live.latest_cursor = Some(cursor);
                        view.start_live_watcher_for(root_path, Some(cursor), cx);
                    }
                    CatchupOutcome::Patched(payload) => {
                        if view.tree_seq == expected_tree_seq && !view.trashing {
                            view.apply_patched_tree(open_seq, payload, true, cx);
                        } else {
                            view.start_live_watcher_for(root_path, view.live.latest_cursor, cx);
                        }
                    }
                    CatchupOutcome::FullRescanRequired(reason) => {
                        tracing::info!(%reason, root = %root_path.display(), "cached index stale; running full scan");
                        view.start_scan_path(root_path, cx);
                    }
                    CatchupOutcome::Unavailable if allow_auto_scan => {
                        view.start_scan_path(root_path, cx);
                    }
                    CatchupOutcome::Unavailable => {
                        view.live.status = LiveSyncStatus::Cached;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Swaps in a patched tree while preserving focus, staged collector items, and active search.
    pub(crate) fn apply_patched_tree(
        &mut self,
        watch_seq: u64,
        payload: PatchPayload,
        from_catchup: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.live.watch_seq != watch_seq {
            return;
        }
        let focused_rel = self
            .tree
            .as_deref()
            .map_or_default(|old| old.relative_path(self.focused_node));

        self.focused_node = rebind_focused_node(&payload.tree, &focused_rel);
        self.hovered_node = None;
        rebind_collector_items(&payload.tree, &mut self.collector);
        if self.collector.is_empty() {
            self.collector_expanded = false;
        }
        self.selected_bloat = rebind_selected_bloat(
            &self.bloat_findings,
            &self.selected_bloat,
            &payload.findings,
        );
        self.bloat_findings = payload.findings;
        self.tree = Some(Arc::clone(&payload.tree));
        self.tree_seq = self.tree_seq.wrapping_add(1);
        self.live.latest_cursor = payload.cursor;
        self.live.status = LiveSyncStatus::Live {
            detail: format_patch_detail(payload.summary),
        };

        self.sync_visuals(cx);
        if !self.search_query.trim().is_empty() {
            self.visible_entries.clear();
        }
        self.refresh_visible_entries(cx);
        cx.notify();

        if from_catchup {
            let root = payload.tree.root_path.clone();
            self.persist_index_now(payload.tree, payload.cursor);
            self.start_live_watcher_for(root, payload.cursor, cx);
        } else {
            self.schedule_index_save(cx);
        }
    }

    /// Persists `tree` and `cursor` to the binary `.skt` index store off the UI thread.
    pub(crate) fn persist_index_now(&self, tree: Arc<ScanTree>, cursor: Option<FsEventCursor>) {
        let store = self.live.index_store.clone();
        let save_gen = Arc::clone(&self.live.save_gen);
        let expected_gen = save_gen.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.runtime.spawn_blocking(move || {
            let meta = make_index_meta(cursor);
            if let Err(err) = store.save_tree_if_latest(&tree, meta, &save_gen, expected_gen) {
                tracing::warn!(%err, root = %tree.root_path.display(), "failed to persist binary index");
            }
        });
    }

    /// Schedules a 3-second debounced `.skt` index persistence to coalesce rapid file churn.
    pub(crate) fn schedule_index_save(&mut self, cx: &mut Context<'_, Self>) {
        self.live.index_save_seq = self.live.index_save_seq.wrapping_add(1);
        let seq = self.live.index_save_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INDEX_SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |view, _| {
                if view.live.index_save_seq == seq
                    && let Some(tree) = view.tree.clone()
                {
                    view.persist_index_now(tree, view.live.latest_cursor);
                }
            });
        })
        .detach();
    }
}
