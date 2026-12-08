use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::category::FileCategory;

/// Stable index into [`ScanTree::nodes`]. `NodeId(0)` is always the scan root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId(pub u32);

/// Filesystem object kind recorded in the arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    Directory,
    File,
    Symlink,
    Other,
}

/// Compact node stored contiguously inside [`ScanTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileNode {
    pub parent: Option<NodeId>,
    pub children_start: u32,
    pub children_len: u32,
    pub name_offset: u32,
    pub name_len: u16,
    pub physical_size: u64,
    pub logical_size: u64,
    pub file_count: u32,
    pub dir_count: u32,
    pub modified_epoch: i64,
    pub kind: NodeKind,
    pub category: FileCategory,
    pub permission_denied: bool,
    pub deleted: bool,
    pub cloud_dataless: bool,
}

/// Summary statistics for a completed scan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanStats {
    pub total_physical_bytes: u64,
    pub total_logical_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub permission_denied_count: u64,
    pub hardlink_deduped_count: u64,
    pub hardlink_saved_bytes: u64,
    pub duration_ms: u64,
    pub volume_total_bytes: Option<u64>,
    pub volume_free_bytes: Option<u64>,
    pub hidden_space_bytes: Option<u64>,
    pub dataless_file_count: u64,
    pub dataless_logical_bytes: u64,
    pub clone_overlap_bytes: Option<u64>,
    pub purgeable_bytes: Option<u64>,
}

/// Lightweight directory summary extracted for SQLite timeline persistence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirSnapshot {
    pub rel_path: String,
    pub physical_size: u64,
    pub file_count: u64,
}

/// Compact arena tree representing a scanned filesystem subtree.
#[derive(Debug, Clone)]
pub struct ScanTree {
    pub root_path: PathBuf,
    pub nodes: Vec<FileNode>,
    pub names: String,
    pub stats: ScanStats,
}

impl ScanTree {
    /// Returns the root node id (`NodeId(0)`).
    #[must_use]
    pub const fn root_id(&self) -> NodeId {
        NodeId(0)
    }

    /// Returns the node at `id` if in bounds.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&FileNode> {
        self.nodes.get(id.0 as usize)
    }

    /// Returns the borrowed name slice for `id`.
    #[must_use]
    pub fn name(&self, id: NodeId) -> &str {
        let Some(node) = self.node(id) else {
            return "";
        };
        let start = node.name_offset as usize;
        let end = start.saturating_add(usize::from(node.name_len));
        self.names.get(start..end).unwrap_or("")
    }

    /// Iterates direct child [`NodeId`]s (already sorted descending by `physical_size`).
    pub fn child_ids(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let range = self.node(id).map_or(0..0, |n| {
            let s = n.children_start;
            s..s.saturating_add(n.children_len)
        });
        range.map(NodeId)
    }

    /// Reconstructs the full filesystem path of `id`.
    #[must_use]
    pub fn full_path(&self, id: NodeId) -> PathBuf {
        let chain = self.breadcrumbs(id);
        let mut path = self.root_path.clone();
        for node_id in chain.into_iter().skip(1) {
            path.push(self.name(node_id));
        }
        path
    }

    /// Returns the slash-separated path relative to `root_path` (`""` for root).
    #[must_use]
    pub fn relative_path(&self, id: NodeId) -> String {
        let chain = self.breadcrumbs(id);
        let mut rel = String::new();
        for node_id in chain.into_iter().skip(1) {
            if !rel.is_empty() {
                rel.push('/');
            }
            rel.push_str(self.name(node_id));
        }
        rel
    }

    /// Returns `[root, ..., id]` ancestry chain.
    #[must_use]
    pub fn breadcrumbs(&self, mut id: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        while let Some(node) = self.node(id) {
            chain.push(id);
            let Some(parent) = node.parent else {
                break;
            };
            id = parent;
        }
        chain.reverse();
        chain
    }

    /// Marks `id` and all descendants as deleted and subtracts sizes/counts from ancestors and stats.
    pub fn mark_deleted(&mut self, id: NodeId) {
        let Some(target) = self.nodes.get(id.0 as usize).copied() else {
            return;
        };
        if target.deleted {
            return;
        }
        let mut anc = target.parent;
        while let Some(pid) = anc {
            let Some(parent) = self.nodes.get(pid.0 as usize) else {
                break;
            };
            if parent.deleted {
                return;
            }
            anc = parent.parent;
        }

        let mut stack = vec![id];
        let mut dl_count = 0u64;
        let mut dl_logical = 0u64;
        while let Some(nid) = stack.pop() {
            let Some(node) = self.nodes.get_mut(nid.0 as usize) else {
                continue;
            };
            if node.deleted {
                continue;
            }
            node.deleted = true;
            if node.kind == NodeKind::File && node.cloud_dataless {
                dl_count += 1;
                dl_logical = dl_logical.saturating_add(node.logical_size);
            }
            stack.extend(self.child_ids(nid));
        }

        let mut cur = target.parent;
        while let Some(pid) = cur {
            let Some(parent) = self.nodes.get_mut(pid.0 as usize) else {
                break;
            };
            parent.physical_size = parent.physical_size.saturating_sub(target.physical_size);
            parent.logical_size = parent.logical_size.saturating_sub(target.logical_size);
            parent.file_count = parent.file_count.saturating_sub(target.file_count);
            parent.dir_count = parent.dir_count.saturating_sub(target.dir_count);
            cur = parent.parent;
        }

        let s = &mut self.stats;
        s.total_physical_bytes = s.total_physical_bytes.saturating_sub(target.physical_size);
        s.total_logical_bytes = s.total_logical_bytes.saturating_sub(target.logical_size);
        s.file_count = s.file_count.saturating_sub(u64::from(target.file_count));
        s.dir_count = s.dir_count.saturating_sub(u64::from(target.dir_count));
        s.dataless_file_count = s.dataless_file_count.saturating_sub(dl_count);
        s.dataless_logical_bytes = s.dataless_logical_bytes.saturating_sub(dl_logical);
    }

    /// Extracts top directories (depth `1..=max_depth`, size `>= min_bytes`) for snapshot diffing.
    #[must_use]
    pub fn top_directories(&self, max_depth: u8, min_bytes: u64, limit: usize) -> Vec<DirSnapshot> {
        let mut out = Vec::new();
        let mut stack = vec![(self.root_id(), 0u8)];
        while let Some((id, depth)) = stack.pop() {
            if depth >= max_depth {
                continue;
            }
            for child_id in self.child_ids(id) {
                let Some(child) = self.node(child_id) else {
                    continue;
                };
                if child.deleted
                    || child.kind != NodeKind::Directory
                    || child.physical_size < min_bytes
                {
                    continue;
                }
                out.push(DirSnapshot {
                    rel_path: self.relative_path(child_id),
                    physical_size: child.physical_size,
                    file_count: u64::from(child.file_count),
                });
                if depth + 1 < max_depth {
                    stack.push((child_id, depth + 1));
                }
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.physical_size));
        out.truncate(limit);
        out
    }
}
