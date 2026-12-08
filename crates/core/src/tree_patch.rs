use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use crate::tree::{NodeId, NodeKind, ScanTree};
use crate::tree_pack::RawTreeNode;
use crate::tree_patch_emit::{DirMeta, Plan, emit_tree};

impl ScanTree {
    /// Resolves a slash-separated relative path (`""` for root) to its live [`NodeId`].
    #[must_use]
    pub fn find_rel_path(&self, rel: &str) -> Option<NodeId> {
        let mut cur = self.root_id();
        if self.node(cur).is_none_or(|n| n.deleted) {
            return None;
        }
        if rel.is_empty() {
            return Some(cur);
        }
        for segment in rel.split('/') {
            if segment.is_empty() {
                return None;
            }
            cur = self.child_ids(cur).find(|&cid| {
                self.node(cid).is_some_and(|n| !n.deleted) && self.name(cid) == segment
            })?;
        }
        Some(cur)
    }
}

/// Incremental replacement specification for a directory node in an existing [`ScanTree`].
#[derive(Debug, Clone, Default)]
pub struct DirPatch {
    /// Existing untouched child subtrees in `old` to copy verbatim into this directory.
    pub kept_subtrees: Vec<NodeId>,
    /// Newly scanned direct files or newly walked subdirectories to splice into this directory.
    pub fresh_children: Vec<RawTreeNode>,
    /// Updated permission-denied flag for this directory.
    pub permission_denied: bool,
    /// Updated modified epoch for this directory (`None` keeps old value).
    pub modified_epoch: Option<i64>,
}

/// Rebuilds a dense, size-sorted [`ScanTree`] from `old` by applying `patches` copy-on-write.
///
/// Tombstoned (`deleted`) nodes in `old` are automatically stripped during compaction, and all
/// ancestor sizes, counts, child sort orders, dominant categories, and [`crate::ScanStats`] are
/// recomputed accurately.
#[must_use]
pub fn patch_tree<S: BuildHasher>(
    old: &ScanTree,
    patches: &HashMap<NodeId, DirPatch, S>,
) -> ScanTree {
    let Some(old_root) = old.node(old.root_id()) else {
        let mut stats = old.stats.clone();
        stats.total_physical_bytes = 0;
        stats.total_logical_bytes = 0;
        stats.file_count = 0;
        stats.dir_count = 0;
        stats.permission_denied_count = 0;
        stats.dataless_file_count = 0;
        stats.dataless_logical_bytes = 0;
        return ScanTree {
            root_path: old.root_path.clone(),
            nodes: Vec::new(),
            names: String::new(),
            stats,
        };
    };

    let dirty = collect_dirty_ancestors(old, patches);
    let root_plan = plan_old_node(old, old.root_id(), patches, &dirty).unwrap_or_else(|| {
        let meta = DirMeta {
            base_phys: 0,
            base_logi: 0,
            modified_epoch: old_root.modified_epoch,
            permission_denied: old_root.permission_denied,
        };
        Plan::rebuilt_dir(old, old.name(old.root_id()), meta, Vec::new())
    });

    let emitted = emit_tree(old, root_plan);
    let mut stats = old.stats.clone();
    if let Some(root) = emitted.nodes.first() {
        stats.total_physical_bytes = root.physical_size;
        stats.total_logical_bytes = root.logical_size;
        stats.file_count = u64::from(root.file_count);
        stats.dir_count = u64::from(root.dir_count);
    }
    stats.permission_denied_count = emitted.permission_denied_count;
    stats.dataless_file_count = emitted.dataless_file_count;
    stats.dataless_logical_bytes = emitted.dataless_logical_bytes;

    ScanTree {
        root_path: old.root_path.clone(),
        nodes: emitted.nodes,
        names: emitted.names,
        stats,
    }
}

fn collect_dirty_ancestors<S: BuildHasher>(
    old: &ScanTree,
    patches: &HashMap<NodeId, DirPatch, S>,
) -> HashSet<NodeId> {
    let mut dirty = HashSet::new();
    for &pid in patches.keys() {
        mark_ancestors(old, pid, &mut dirty);
    }
    for (idx, node) in old.nodes.iter().enumerate() {
        if node.deleted
            && let Ok(raw) = u32::try_from(idx)
        {
            mark_ancestors(old, NodeId(raw), &mut dirty);
        }
    }
    dirty
}

fn mark_ancestors(old: &ScanTree, mut id: NodeId, dirty: &mut HashSet<NodeId>) {
    while let Some(node) = old.node(id) {
        if !dirty.insert(id) {
            break;
        }
        let Some(parent) = node.parent else {
            break;
        };
        id = parent;
    }
}

fn plan_old_node<'a, S: BuildHasher>(
    old: &'a ScanTree,
    id: NodeId,
    patches: &'a HashMap<NodeId, DirPatch, S>,
    dirty: &HashSet<NodeId>,
) -> Option<Plan<'a>> {
    let src = old.node(id)?;
    if src.deleted {
        return None;
    }
    if !dirty.contains(&id) || src.kind != NodeKind::Directory {
        return Some(Plan::Verbatim(id));
    }
    let (children, permission_denied, modified_epoch) = if let Some(patch) = patches.get(&id) {
        let mut kids = Vec::with_capacity(patch.kept_subtrees.len() + patch.fresh_children.len());
        for &kept_id in &patch.kept_subtrees {
            if let Some(plan) = plan_old_node(old, kept_id, patches, dirty) {
                kids.push(plan);
            }
        }
        for fresh in &patch.fresh_children {
            kids.push(plan_raw_node(old, fresh));
        }
        (
            kids,
            patch.permission_denied,
            patch.modified_epoch.unwrap_or(src.modified_epoch),
        )
    } else {
        let mut kids = Vec::with_capacity(src.children_len as usize);
        for cid in old.child_ids(id) {
            if let Some(plan) = plan_old_node(old, cid, patches, dirty) {
                kids.push(plan);
            }
        }
        (kids, src.permission_denied, src.modified_epoch)
    };
    let meta = DirMeta {
        base_phys: 0,
        base_logi: 0,
        modified_epoch,
        permission_denied,
    };
    Some(Plan::rebuilt_dir(old, old.name(id), meta, children))
}

fn plan_raw_node<'a>(old: &ScanTree, raw: &'a RawTreeNode) -> Plan<'a> {
    if raw.kind != NodeKind::Directory {
        return Plan::from_raw_leaf(raw);
    }
    let children = raw
        .children
        .iter()
        .map(|child| plan_raw_node(old, child))
        .collect();
    let meta = DirMeta {
        base_phys: raw.physical_size,
        base_logi: raw.logical_size,
        modified_epoch: raw.modified_epoch,
        permission_denied: raw.permission_denied,
    };
    Plan::rebuilt_dir(old, &raw.name, meta, children)
}
