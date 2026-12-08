use std::path::PathBuf;

use crate::category::{FileCategory, classify_dir, classify_file};
use crate::tree::{FileNode, NodeId, NodeKind, ScanStats, ScanTree};

/// Unpacked staging node used during scan assembly before contiguous packing.
#[derive(Debug, Clone)]
pub struct RawTreeNode {
    pub name: String,
    pub kind: NodeKind,
    pub physical_size: u64,
    pub logical_size: u64,
    pub modified_epoch: i64,
    pub permission_denied: bool,
    pub cloud_dataless: bool,
    pub children: Vec<RawTreeNode>,
}

/// Packs a hierarchical [`RawTreeNode`] into a flat, size-sorted [`ScanTree`].
#[must_use]
pub fn pack_tree(root_path: PathBuf, mut root: RawTreeNode, mut stats: ScanStats) -> ScanTree {
    let (tot_p, tot_l) = rollup(&mut root);
    let mut nodes = Vec::new();
    let mut names = String::new();
    let root_cat = classify_raw(&root);
    push_node(&root, None, root_cat, &mut nodes, &mut names);

    let mut queue = vec![(0usize, root)];
    let mut head = 0usize;
    while head < queue.len() {
        let (parent_idx, raw_children) = {
            let entry = &mut queue[head];
            (entry.0, std::mem::take(&mut entry.1.children))
        };
        head += 1;
        let start = u32::try_from(nodes.len()).unwrap_or(u32::MAX);
        let count = u32::try_from(raw_children.len()).unwrap_or(u32::MAX);
        if let Some(p) = nodes.get_mut(parent_idx) {
            p.children_start = start;
            p.children_len = count;
        }
        for child in raw_children {
            let cat = classify_raw(&child);
            let idx = push_node(
                &child,
                Some(NodeId(u32::try_from(parent_idx).unwrap_or(0))),
                cat,
                &mut nodes,
                &mut names,
            );
            if !child.children.is_empty() {
                queue.push((idx, child));
            }
        }
    }

    aggregate_packed_counts(&mut nodes);
    stats.total_physical_bytes = tot_p;
    stats.total_logical_bytes = tot_l;
    if let Some(root_node) = nodes.first() {
        stats.file_count = u64::from(root_node.file_count);
        stats.dir_count = u64::from(root_node.dir_count);
    }
    let (dl_count, dl_logical) = summarize_dataless(&nodes);
    stats.dataless_file_count = dl_count;
    stats.dataless_logical_bytes = dl_logical;

    ScanTree {
        root_path,
        nodes,
        names,
        stats,
    }
}

fn classify_raw(raw: &RawTreeNode) -> FileCategory {
    if raw.kind == NodeKind::Directory {
        classify_dir(&raw.name)
    } else {
        classify_file(&raw.name)
    }
}

fn rollup(node: &mut RawTreeNode) -> (u64, u64) {
    if node.kind != NodeKind::Directory {
        return (node.physical_size, node.logical_size);
    }
    let mut phys = node.physical_size;
    let mut logi = node.logical_size;
    for child in &mut node.children {
        let (cp, cl) = rollup(child);
        phys = phys.saturating_add(cp);
        logi = logi.saturating_add(cl);
    }
    node.children
        .sort_by_key(|a| std::cmp::Reverse(a.physical_size));
    node.physical_size = phys;
    node.logical_size = logi;
    (phys, logi)
}

fn aggregate_packed_counts(nodes: &mut [FileNode]) {
    for idx in (0..nodes.len()).rev() {
        if nodes[idx].kind != NodeKind::Directory {
            continue;
        }
        let start = nodes[idx].children_start as usize;
        let end = start
            .saturating_add(nodes[idx].children_len as usize)
            .min(nodes.len());
        let mut fc = 0u32;
        let mut dc = 1u32;
        let mut cat_bytes = [0u64; 8];
        for child in &nodes[start..end] {
            fc = fc.saturating_add(child.file_count);
            dc = dc.saturating_add(child.dir_count);
            cat_bytes[child.category as usize] =
                cat_bytes[child.category as usize].saturating_add(child.physical_size);
        }
        nodes[idx].file_count = fc;
        nodes[idx].dir_count = dc;
        if nodes[idx].category == FileCategory::Other {
            nodes[idx].category = dominant_category(&cat_bytes);
        }
    }
}

fn push_node(
    raw: &RawTreeNode,
    parent: Option<NodeId>,
    category: FileCategory,
    nodes: &mut Vec<FileNode>,
    names: &mut String,
) -> usize {
    let (name_offset, name_len) = push_name(&raw.name, names);
    let idx = nodes.len();
    nodes.push(FileNode {
        parent,
        children_start: 0,
        children_len: 0,
        name_offset,
        name_len,
        physical_size: raw.physical_size,
        logical_size: raw.logical_size,
        file_count: u32::from(raw.kind == NodeKind::File),
        dir_count: u32::from(raw.kind == NodeKind::Directory),
        modified_epoch: raw.modified_epoch,
        kind: raw.kind,
        category,
        permission_denied: raw.permission_denied,
        deleted: false,
        cloud_dataless: raw.cloud_dataless,
    });
    idx
}

fn summarize_dataless(nodes: &[FileNode]) -> (u64, u64) {
    let mut count = 0u64;
    let mut logical = 0u64;
    for node in nodes {
        if !node.deleted && node.kind == NodeKind::File && node.cloud_dataless {
            count += 1;
            logical = logical.saturating_add(node.logical_size);
        }
    }
    (count, logical)
}

pub(crate) fn push_name(name: &str, names: &mut String) -> (u32, u16) {
    let name_offset = u32::try_from(names.len()).unwrap_or(u32::MAX);
    let max_len = usize::from(u16::MAX);
    let mut end = name.len().min(max_len);
    while end > 0 && !name.is_char_boundary(end) {
        end -= 1;
    }
    let truncated = &name[..end];
    names.push_str(truncated);
    let name_len = u16::try_from(truncated.len()).unwrap_or(u16::MAX);
    (name_offset, name_len)
}

pub(crate) fn dominant_category(cat_bytes: &[u64; 8]) -> FileCategory {
    let variants = [
        FileCategory::Code,
        FileCategory::Media,
        FileCategory::Archives,
        FileCategory::Apps,
        FileCategory::Caches,
        FileCategory::AiData,
        FileCategory::System,
        FileCategory::Other,
    ];
    let mut best = FileCategory::Other;
    let mut best_val = 0u64;
    for (i, &val) in cat_bytes.iter().enumerate() {
        if val > best_val {
            best_val = val;
            best = variants[i];
        }
    }
    best
}
