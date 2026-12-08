use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::Context;
use sektor_core::ScanTree;
use sektor_platform::FsEventCursor;

use crate::live_state::{LiveSyncStatus, rebind_collector_items, rebind_focused_node};
use crate::live_sync_worker::{
    CachedTree, CatchupOutcome, PatchPayload, cursor_from_meta, format_patch_detail,
    rebind_selected_bloat, run_catchup_blocking, save_index_and_timeline_blocking,
};
use crate::pro_state::rebind_duplicate_groups;
use crate::state::build_direct_entries;
use crate::workspace_view::WorkspaceView;

const INDEX_SAVE_DEBOUNCE: Duration = Duration::from_secs(3);

impl WorkspaceView {
    pub(crate) fn hydrate_cached_and_sync(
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
        self.pro.reset_for_new_tree(cached.largest_files);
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
                view.apply_catchup_outcome(
                    open_seq,
                    expected_tree_seq,
                    root_path,
                    allow_auto_scan,
                    outcome,
                    cx,
                );
            });
        })
        .detach();
    }

    fn apply_catchup_outcome(
        &mut self,
        open_seq: u64,
        expected_tree_seq: u64,
        root_path: PathBuf,
        allow_auto_scan: bool,
        outcome: CatchupOutcome,
        cx: &mut Context<'_, Self>,
    ) {
        if self.live.watch_seq != open_seq || self.active_scan.is_some() {
            return;
        }
        match outcome {
            CatchupOutcome::UpToDate(cursor) => {
                self.live.latest_cursor = Some(cursor);
                self.start_live_watcher_for(root_path, Some(cursor), cx);
            }
            CatchupOutcome::Patched(payload)
                if self.tree_seq == expected_tree_seq && !self.trashing =>
            {
                self.apply_patched_tree(open_seq, payload, true, cx);
            }
            CatchupOutcome::Patched(_) => {
                self.start_live_watcher_for(root_path, self.live.latest_cursor, cx);
            }
            CatchupOutcome::FullRescanRequired(reason) => {
                tracing::info!(%reason, root = %root_path.display(), "cached index stale; running full scan");
                self.start_scan_path(root_path, cx);
            }
            CatchupOutcome::Unavailable if allow_auto_scan => self.start_scan_path(root_path, cx),
            CatchupOutcome::Unavailable => {
                self.live.status = LiveSyncStatus::Cached;
                cx.notify();
            }
        }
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
        self.pro.largest_files = payload.largest_files;
        rebind_duplicate_groups(&payload.tree, &mut self.pro.duplicates);
        self.pro.context_menu = None;
        self.pro.confirm_permanent_delete = false;
        self.tree = Some(Arc::clone(&payload.tree));
        self.tree_seq = self.tree_seq.wrapping_add(1);
        self.live.latest_cursor = payload.cursor;
        self.live.status = LiveSyncStatus::Live {
            detail: format_patch_detail(payload.summary),
        };

        self.sync_visuals(cx);
        if !self.search_query.trim().is_empty() {
            self.visible_entries.clear();
            self.pro.selected_list_idx = None;
        }
        self.refresh_visible_entries(cx);
        self.clamp_list_selection();
        cx.notify();

        if from_catchup {
            let root = payload.tree.root_path.clone();
            self.persist_index_now(payload.tree, payload.cursor, true);
            self.start_live_watcher_for(root, payload.cursor, cx);
        } else {
            self.schedule_index_save(true, cx);
        }
    }

    /// Persists `tree` and `cursor` to the binary `.skt` index store off the UI thread.
    pub(crate) fn persist_index_now(
        &self,
        tree: Arc<ScanTree>,
        cursor: Option<FsEventCursor>,
        record_timeline: bool,
    ) {
        let store = self.live.index_store.clone();
        let db = record_timeline.then(|| self.db.clone());
        let save_gen = Arc::clone(&self.live.save_gen);
        let expected_gen = save_gen.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.runtime.spawn_blocking(move || {
            save_index_and_timeline_blocking(
                &store,
                db.as_ref(),
                &tree,
                cursor,
                &save_gen,
                expected_gen,
            );
        });
    }

    /// Schedules a 3-second debounced `.skt` index persistence to coalesce rapid file churn.
    pub(crate) fn schedule_index_save(
        &mut self,
        record_timeline: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.live.index_save_seq = self.live.index_save_seq.wrapping_add(1);
        let seq = self.live.index_save_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INDEX_SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |view, _| {
                if view.live.index_save_seq == seq
                    && let Some(tree) = view.tree.clone()
                {
                    view.persist_index_now(tree, view.live.latest_cursor, record_timeline);
                }
            });
        })
        .detach();
    }
}
