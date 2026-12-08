use std::collections::HashSet;
use std::sync::Arc;

use gpui::Context;
use sektor_core::{NodeId, SizeUnit};

use crate::collector_helpers::{
    clone_and_mark_deleted, delete_items_blocking, find_live_ancestor, format_delete_toast,
    is_node_live, prune_deleted_duplicates, stage_item,
};
use crate::state::CollectorItem;
use crate::workspace_view::WorkspaceView;

impl WorkspaceView {
    /// Returns whether `id` is currently staged in the Collector bar.
    #[must_use]
    pub(crate) fn is_collected(&self, id: NodeId) -> bool {
        self.collector.iter().any(|item| item.node_id == id)
    }

    /// Returns total reclaimable bytes across all staged Collector items.
    #[must_use]
    pub(crate) fn collector_total_bytes(&self) -> u64 {
        self.collector
            .iter()
            .fold(0u64, |acc, item| acc.saturating_add(item.physical_size))
    }

    /// Stages or unstages a tree node in the bottom Collector bar.
    pub(crate) fn toggle_collect_node(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        if self.trashing {
            return;
        }
        if let Some(pos) = self.collector.iter().position(|item| item.node_id == id) {
            self.collector.remove(pos);
            self.pro.confirm_permanent_delete = false;
            if self.collector.is_empty() {
                self.collector_expanded = false;
            }
            cx.notify();
            return;
        }
        let Some(item) = self.tree.as_deref().and_then(|t| {
            let node = t.node(id)?;
            (!node.deleted).then(|| CollectorItem {
                node_id: id,
                path: t.full_path(id),
                label: t.name(id).to_owned(),
                physical_size: node.physical_size,
            })
        }) else {
            return;
        };
        if !stage_item(&mut self.collector, item) {
            self.show_toast(
                "Item is already covered by a staged parent folder".to_owned(),
                false,
                cx,
            );
            return;
        }
        self.pro.confirm_permanent_delete = false;
        cx.notify();
    }

    /// Removes a single item from the Collector bar.
    pub(crate) fn remove_collector_item(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        if self.trashing {
            return;
        }
        self.collector.retain(|item| item.node_id != id);
        self.pro.confirm_permanent_delete = false;
        if self.collector.is_empty() {
            self.collector_expanded = false;
        }
        cx.notify();
    }

    /// Clears all items from the Collector bar.
    pub(crate) fn clear_collector(&mut self, cx: &mut Context<'_, Self>) {
        if self.trashing {
            return;
        }
        self.collector.clear();
        self.collector_expanded = false;
        self.pro.confirm_permanent_delete = false;
        cx.notify();
    }

    /// Expands or collapses the staged Collector drawer.
    pub(crate) fn toggle_collector_expanded(&mut self, cx: &mut Context<'_, Self>) {
        self.collector_expanded = !self.collector_expanded;
        cx.notify();
    }

    /// Arms 2-step confirmation for permanent deletion of staged Collector items.
    pub(crate) fn arm_permanent_delete(&mut self, cx: &mut Context<'_, Self>) {
        if !self.collector.is_empty() && !self.trashing {
            self.pro.confirm_permanent_delete = true;
            cx.notify();
        }
    }

    /// Cancels armed permanent deletion confirmation.
    pub(crate) fn cancel_permanent_delete(&mut self, cx: &mut Context<'_, Self>) {
        if self.pro.confirm_permanent_delete {
            self.pro.confirm_permanent_delete = false;
            cx.notify();
        }
    }

    /// Executes permanent deletion once armed via 2-step confirmation.
    pub(crate) fn confirm_permanent_delete(&mut self, cx: &mut Context<'_, Self>) {
        if self.pro.confirm_permanent_delete {
            self.execute_collector_delete(true, cx);
        }
    }

    /// Moves all staged Collector items to the OS Trash off the UI thread.
    pub(crate) fn trash_collector_items(&mut self, cx: &mut Context<'_, Self>) {
        self.execute_collector_delete(false, cx);
    }

    fn execute_collector_delete(&mut self, permanent: bool, cx: &mut Context<'_, Self>) {
        if self.collector.is_empty() || self.trashing {
            return;
        }
        self.trashing = true;
        self.pro.confirm_permanent_delete = false;
        let items = self.collector.clone();
        let unit = self.config.size_unit;
        let tree_seq = self.tree_seq;
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(delete_items_blocking(items, permanent));
        });

        cx.spawn(async move |this, cx| match rx.recv().await {
            Ok((succeeded, failed)) => {
                let _ = this.update(cx, |view, cx| {
                    view.finish_delete(tree_seq, unit, permanent, &succeeded, &failed, cx);
                });
            }
            Err(_) => {
                let _ = this.update(cx, |view, cx| {
                    view.trashing = false;
                    view.flush_pending_resync(cx);
                    view.show_toast("Delete operation interrupted".to_owned(), true, cx);
                });
            }
        })
        .detach();
    }

    fn finish_delete(
        &mut self,
        tree_seq: u64,
        unit: SizeUnit,
        permanent: bool,
        succeeded: &[CollectorItem],
        failed: &[(CollectorItem, String)],
        cx: &mut Context<'_, Self>,
    ) {
        let ok_ids: Vec<NodeId> = succeeded.iter().map(|i| i.node_id).collect();
        let ok_set: HashSet<NodeId> = ok_ids.iter().copied().collect();
        let reclaimed = succeeded
            .iter()
            .fold(0u64, |acc, i| acc.saturating_add(i.physical_size));
        let msg = format_delete_toast(permanent, succeeded.len(), failed, reclaimed, unit);
        let has_err = !failed.is_empty();

        if !ok_ids.is_empty() {
            self.load_system_info(cx);
        }

        if !ok_ids.is_empty() && self.tree_seq == tree_seq {
            self.collector.retain(|i| !ok_set.contains(&i.node_id));
            self.selected_bloat.retain(|id| !ok_set.contains(id));
            if self.collector.is_empty() {
                self.collector_expanded = false;
            }
            let shared_tree = self.tree.as_mut().and_then(|tree_arc| {
                if let Some(tree) = Arc::get_mut(tree_arc) {
                    for &id in &ok_ids {
                        tree.mark_deleted(id);
                    }
                    None
                } else {
                    Some(Arc::clone(tree_arc))
                }
            });
            if let Some(shared) = shared_tree {
                cx.notify();
                let (tx, rx) = async_channel::bounded(1);
                self.runtime.spawn_blocking(move || {
                    let _ = tx.send_blocking(clone_and_mark_deleted(&shared, &ok_ids));
                });
                cx.spawn(async move |this, cx| {
                    let updated = rx.recv().await.ok();
                    let _ = this.update(cx, |view, cx| {
                        view.trashing = false;
                        if let Some(new_tree) = updated
                            && view.tree_seq == tree_seq
                        {
                            view.tree = Some(new_tree);
                            view.reconcile_after_delete(cx);
                        }
                        view.flush_pending_resync(cx);
                        view.show_toast(msg, has_err, cx);
                    });
                })
                .detach();
                return;
            }
            self.trashing = false;
            self.reconcile_after_delete(cx);
        }
        self.trashing = false;
        self.flush_pending_resync(cx);
        self.show_toast(msg, has_err, cx);
    }

    fn reconcile_after_delete(&mut self, cx: &mut Context<'_, Self>) {
        self.tree_seq = self.tree_seq.wrapping_add(1);
        self.pro.context_menu = None;
        self.pro.selected_list_idx = None;
        if let Some(tree) = self.tree.as_deref() {
            self.focused_node = find_live_ancestor(tree, self.focused_node);
            if self.hovered_node.is_some_and(|id| !is_node_live(tree, id)) {
                self.hovered_node = None;
            }
            self.bloat_findings
                .retain(|f| is_node_live(tree, f.node_id));
            self.selected_bloat.retain(|id| is_node_live(tree, *id));
            self.pro
                .largest_files
                .retain(|e| is_node_live(tree, e.node_id));
            prune_deleted_duplicates(tree, &mut self.pro.duplicates);
        }
        if self.tree.is_some() {
            self.schedule_index_save(false, cx);
        }
        self.sync_visuals(cx);
        self.refresh_visible_entries(cx);
        self.flush_pending_resync(cx);
    }
}
