use std::sync::Arc;

use sektor_core::{BloatFinding, NodeId, ScanTree, SizeUnit, format_bytes};
use sektor_platform::move_to_trash;

use crate::state::CollectorItem;

/// Moves each staged item to the OS Trash on a worker thread, partitioning outcomes.
#[must_use]
pub(crate) fn trash_items_blocking(
    items: Vec<CollectorItem>,
) -> (Vec<CollectorItem>, Vec<(CollectorItem, String)>) {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    for item in items {
        match move_to_trash(&item.path) {
            Ok(()) => succeeded.push(item),
            Err(err) => failed.push((item, err.to_string())),
        }
    }
    (succeeded, failed)
}

/// Clones a shared [`ScanTree`] off the UI thread and marks deleted nodes.
#[must_use]
pub(crate) fn clone_and_mark_deleted(shared: &ScanTree, ids: &[NodeId]) -> Arc<ScanTree> {
    let mut cloned = shared.clone();
    for &id in ids {
        cloned.mark_deleted(id);
    }
    Arc::new(cloned)
}

/// Stages `item` into `collector`, deduplicating ancestor/descendant overlaps.
pub(crate) fn stage_item(collector: &mut Vec<CollectorItem>, item: CollectorItem) -> bool {
    if collector
        .iter()
        .any(|existing| existing.node_id == item.node_id || item.path.starts_with(&existing.path))
    {
        return false;
    }
    collector.retain(|existing| !existing.path.starts_with(&item.path));
    collector.push(item);
    true
}

/// Stages a batch of items into `collector`, returning how many were newly added.
pub(crate) fn stage_batch(collector: &mut Vec<CollectorItem>, items: Vec<CollectorItem>) -> usize {
    items
        .into_iter()
        .filter(|item| stage_item(collector, item.clone()))
        .count()
}

/// Converts matching bloat findings into [`CollectorItem`] records.
#[must_use]
pub(crate) fn collect_bloat_items(
    findings: &[BloatFinding],
    pred: impl Fn(&BloatFinding) -> bool,
) -> Vec<CollectorItem> {
    findings
        .iter()
        .filter(|f| pred(f))
        .map(|f| CollectorItem {
            node_id: f.node_id,
            path: f.path.clone(),
            label: f.rule_name.clone(),
            physical_size: f.reclaimable_bytes,
        })
        .collect()
}

/// Returns whether `id` exists in `tree` and neither `id` nor any ancestor is marked deleted.
#[must_use]
pub(crate) fn is_node_live(tree: &ScanTree, mut id: NodeId) -> bool {
    while let Some(node) = tree.node(id) {
        if node.deleted {
            return false;
        }
        let Some(parent) = node.parent else {
            return true;
        };
        id = parent;
    }
    false
}

/// Walks upward from `id` until reaching a non-deleted ancestor, stopping cleanly at root.
#[must_use]
pub(crate) fn find_live_ancestor(tree: &ScanTree, mut id: NodeId) -> NodeId {
    while !is_node_live(tree, id) {
        let Some(node) = tree.node(id) else {
            return tree.root_id();
        };
        let Some(parent) = node.parent else {
            break;
        };
        id = parent;
    }
    id
}

/// Builds the summary toast message for a completed Trash batch.
#[must_use]
pub(crate) fn format_trash_toast(
    ok_n: usize,
    failed: &[(CollectorItem, String)],
    reclaimed: u64,
    unit: SizeUnit,
) -> String {
    let fail_n = failed.len();
    let first_err = failed.first().map_or("unknown error", |(_, e)| e.as_str());
    if fail_n == 0 {
        let p = if ok_n == 1 { "" } else { "s" };
        format!(
            "Moved {ok_n} item{p} to Trash ({} reclaimed)",
            format_bytes(reclaimed, unit)
        )
    } else if ok_n == 0 {
        format!("Failed to move {fail_n} item(s) to Trash: {first_err}")
    } else {
        format!(
            "Moved {ok_n} to Trash ({} reclaimed); {fail_n} failed: {first_err}",
            format_bytes(reclaimed, unit)
        )
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sektor_core::{NodeKind, RawTreeNode, ScanStats, pack_tree};

    use super::*;

    fn raw(name: &str, kind: NodeKind, size: u64, children: Vec<RawTreeNode>) -> RawTreeNode {
        RawTreeNode {
            name: name.to_owned(),
            kind,
            physical_size: size,
            logical_size: size,
            modified_epoch: 0,
            permission_denied: false,
            children,
        }
    }

    #[test]
    fn test_live_ancestor_walks_up_and_stops_if_root_deleted() {
        let root = raw(
            "root",
            NodeKind::Directory,
            0,
            vec![raw(
                "parent",
                NodeKind::Directory,
                0,
                vec![raw("child", NodeKind::Directory, 100, vec![])],
            )],
        );
        let mut tree = pack_tree(PathBuf::from("/root"), root, ScanStats::default());
        let parent_id = tree.child_ids(tree.root_id()).next().expect("parent");
        let child_id = tree.child_ids(parent_id).next().expect("child");

        assert!(is_node_live(&tree, child_id));
        tree.mark_deleted(parent_id);
        assert!(!is_node_live(&tree, parent_id));
        assert!(!is_node_live(&tree, child_id));
        assert_eq!(find_live_ancestor(&tree, child_id), tree.root_id());

        tree.mark_deleted(tree.root_id());
        assert!(!is_node_live(&tree, tree.root_id()));
        assert_eq!(find_live_ancestor(&tree, tree.root_id()), tree.root_id());
    }
}
