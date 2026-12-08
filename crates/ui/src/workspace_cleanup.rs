use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::Context;
use sektor_core::{BloatSafety, NodeId};
use sektor_infra::find_duplicate_files;

use crate::collector_helpers::{collect_bloat_items, is_node_live, stage_batch};
use crate::pro_state::{CleanupTab, rebind_duplicate_groups};
use crate::state::CollectorItem;
use crate::workspace_view::WorkspaceView;

const DUPES_MIN_BYTES: u64 = 1_000_000;
const DUPES_LIMIT: usize = 100;

impl WorkspaceView {
    /// Switches the active Smart Cleanup sub-tab (`Bloat`, `Largest`, or `Duplicates`).
    pub(crate) fn set_cleanup_tab(&mut self, tab: CleanupTab, cx: &mut Context<'_, Self>) {
        if self.pro.cleanup_tab != tab {
            self.pro.cleanup_tab = tab;
            cx.notify();
        }
    }

    /// Updates the safety tier filter inside the Dev & AI Bloat sub-tab.
    pub(crate) fn set_cleanup_safety_filter(
        &mut self,
        filter: Option<BloatSafety>,
        cx: &mut Context<'_, Self>,
    ) {
        if self.pro.cleanup_safety_filter != filter {
            self.pro.cleanup_safety_filter = filter;
            cx.notify();
        }
    }

    /// Syncs the live text filter for Dev & AI Bloat findings when the search input changes.
    pub(crate) fn on_cleanup_search_change(&mut self, cx: &mut Context<'_, Self>) {
        let query = self.pro.cleanup_search_input.read(cx).value().to_owned();
        if query != self.pro.cleanup_query {
            self.pro.cleanup_query = query;
            cx.notify();
        }
    }

    /// Toggles selection of a bloat finding checkbox.
    pub(crate) fn toggle_bloat_selection(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        if !self.selected_bloat.remove(&id) {
            self.selected_bloat.insert(id);
        }
        cx.notify();
    }

    /// Stages all `BloatSafety::Safe` findings into the Collector bar.
    pub(crate) fn stage_all_safe_bloat(&mut self, cx: &mut Context<'_, Self>) {
        if self.trashing {
            return;
        }
        let items = collect_bloat_items(&self.bloat_findings, |f| f.safety == BloatSafety::Safe);
        let added = stage_batch(&mut self.collector, items);
        if added > 0 {
            self.pro.confirm_permanent_delete = false;
            self.show_toast(format!("Staged {added} safe cleanup item(s)"), false, cx);
        }
    }

    /// Stages all user-checked bloat findings into the Collector bar.
    pub(crate) fn stage_selected_bloat(&mut self, cx: &mut Context<'_, Self>) {
        if self.trashing {
            return;
        }
        let selected = &self.selected_bloat;
        let items = collect_bloat_items(&self.bloat_findings, |f| selected.contains(&f.node_id));
        let added = stage_batch(&mut self.collector, items);
        self.selected_bloat.clear();
        if added > 0 {
            self.pro.confirm_permanent_delete = false;
            self.show_toast(format!("Staged {added} selected item(s)"), false, cx);
        } else {
            cx.notify();
        }
    }

    /// Starts an on-demand off-thread duplicate file scan for the currently loaded tree.
    pub(crate) fn start_duplicates_scan(&mut self, cx: &mut Context<'_, Self>) {
        let Some(tree) = self.tree.clone() else {
            return;
        };
        self.pro.cancel_and_reset_duplicates();
        let seq = self.pro.dupes_seq;
        let root_seq = self.pro.root_seq;
        let cancel = Arc::new(AtomicBool::new(false));
        self.pro.dupes_cancel = Some(Arc::clone(&cancel));
        self.pro.dupes_scanning = true;
        cx.notify();

        let worker_cancel = Arc::clone(&cancel);
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let groups = find_duplicate_files(&tree, DUPES_MIN_BYTES, DUPES_LIMIT, &worker_cancel);
            let _ = tx.send_blocking(groups);
        });

        cx.spawn(async move |this, cx| {
            let result = rx.recv().await;
            let _ = this.update(cx, |view, cx| {
                if view.pro.dupes_seq != seq || view.pro.root_seq != root_seq {
                    return;
                }
                view.pro.dupes_scanning = false;
                view.pro.dupes_cancel = None;
                if cancel.load(Ordering::Acquire) {
                    cx.notify();
                    return;
                }
                if let Ok(mut groups) = result
                    && let Some(current_tree) = view.tree.as_deref()
                {
                    rebind_duplicate_groups(current_tree, &mut groups);
                    view.pro.duplicates = groups;
                    view.pro.dupes_scanned = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancels an active duplicate scan without losing the loaded tree.
    pub(crate) fn cancel_duplicates_scan(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(flag) = self.pro.dupes_cancel.take() {
            flag.store(true, Ordering::Release);
        }
        self.pro.dupes_seq = self.pro.dupes_seq.wrapping_add(1);
        self.pro.dupes_scanning = false;
        cx.notify();
    }

    /// Stages all extra copies in duplicate group `group_idx` (preserving index 0, the newest copy).
    pub(crate) fn stage_duplicate_extras(&mut self, group_idx: usize, cx: &mut Context<'_, Self>) {
        if self.trashing {
            return;
        }
        let Some(tree) = self.tree.as_deref() else {
            return;
        };
        let Some(group) = self.pro.duplicates.get(group_idx) else {
            return;
        };
        let items: Vec<CollectorItem> = group
            .files
            .iter()
            .skip(1)
            .filter_map(|f| {
                if !is_node_live(tree, f.node_id) {
                    return None;
                }
                let node = tree.node(f.node_id)?;
                Some(CollectorItem {
                    node_id: f.node_id,
                    path: tree.full_path(f.node_id),
                    label: tree.name(f.node_id).to_owned(),
                    physical_size: node.physical_size,
                })
            })
            .collect();
        let added = stage_batch(&mut self.collector, items);
        if added > 0 {
            self.pro.confirm_permanent_delete = false;
            let noun = if added == 1 { "copy" } else { "copies" };
            self.show_toast(format!("Staged {added} extra duplicate {noun}"), false, cx);
        } else {
            self.show_toast("Extra copies are already staged".to_owned(), false, cx);
        }
    }
}
