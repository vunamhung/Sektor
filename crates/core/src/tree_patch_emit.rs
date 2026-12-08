use std::cmp::Reverse;
use std::collections::VecDeque;

use crate::category::{FileCategory, classify_dir, classify_file};
use crate::tree::{FileNode, NodeId, NodeKind, ScanTree};
use crate::tree_pack::{RawTreeNode, dominant_category, push_name};

#[derive(Clone, Copy)]
pub(crate) struct DirMeta {
    pub(crate) base_phys: u64,
    pub(crate) base_logi: u64,
    pub(crate) modified_epoch: i64,
    pub(crate) permission_denied: bool,
}

pub(crate) struct RebuiltNode<'a> {
    name: &'a str,
    kind: NodeKind,
    physical_size: u64,
    logical_size: u64,
    file_count: u32,
    dir_count: u32,
    modified_epoch: i64,
    category: FileCategory,
    permission_denied: bool,
    cloud_dataless: bool,
    children: Vec<Plan<'a>>,
}

pub(crate) enum Plan<'a> {
    Verbatim(NodeId),
    Rebuilt(RebuiltNode<'a>),
}

impl<'a> Plan<'a> {
    pub(crate) fn from_raw_leaf(raw: &'a RawTreeNode) -> Self {
        Self::Rebuilt(RebuiltNode {
            name: &raw.name,
            kind: raw.kind,
            physical_size: raw.physical_size,
            logical_size: raw.logical_size,
            file_count: u32::from(raw.kind == NodeKind::File),
            dir_count: 0,
            modified_epoch: raw.modified_epoch,
            category: classify_file(&raw.name),
            permission_denied: raw.permission_denied,
            cloud_dataless: raw.cloud_dataless,
            children: Vec::new(),
        })
    }

    pub(crate) fn rebuilt_dir(
        old: &ScanTree,
        name: &'a str,
        meta: DirMeta,
        mut children: Vec<Self>,
    ) -> Self {
        children.sort_by_key(|child| Reverse(child.physical_size(old)));
        let mut phys = meta.base_phys;
        let mut logi = meta.base_logi;
        let mut fc = 0u32;
        let mut dc = 1u32;
        let mut cat_bytes = [0u64; 8];
        for child in &children {
            let (cp, cl, cfc, cdc, ccat) = child.metrics(old);
            phys = phys.saturating_add(cp);
            logi = logi.saturating_add(cl);
            fc = fc.saturating_add(cfc);
            dc = dc.saturating_add(cdc);
            cat_bytes[ccat as usize] = cat_bytes[ccat as usize].saturating_add(cp);
        }
        let base_cat = classify_dir(name);
        let category = if base_cat == FileCategory::Other {
            dominant_category(&cat_bytes)
        } else {
            base_cat
        };
        Self::Rebuilt(RebuiltNode {
            name,
            kind: NodeKind::Directory,
            physical_size: phys,
            logical_size: logi,
            file_count: fc,
            dir_count: dc,
            modified_epoch: meta.modified_epoch,
            category,
            permission_denied: meta.permission_denied,
            cloud_dataless: false,
            children,
        })
    }

    fn physical_size(&self, old: &ScanTree) -> u64 {
        match self {
            Self::Verbatim(id) => old.node(*id).map_or(0, |n| n.physical_size),
            Self::Rebuilt(n) => n.physical_size,
        }
    }

    fn metrics(&self, old: &ScanTree) -> (u64, u64, u32, u32, FileCategory) {
        match self {
            Self::Verbatim(id) => old
                .node(*id)
                .map_or((0, 0, 0, 0, FileCategory::Other), |n| {
                    (
                        n.physical_size,
                        n.logical_size,
                        n.file_count,
                        n.dir_count,
                        n.category,
                    )
                }),
            Self::Rebuilt(n) => (
                n.physical_size,
                n.logical_size,
                n.file_count,
                n.dir_count,
                n.category,
            ),
        }
    }
}

enum PendingChildren<'a> {
    Verbatim(NodeId),
    Rebuilt(Vec<Plan<'a>>),
}

#[derive(Default)]
pub(crate) struct EmitOutput {
    pub(crate) nodes: Vec<FileNode>,
    pub(crate) names: String,
    pub(crate) permission_denied_count: u64,
    pub(crate) dataless_file_count: u64,
    pub(crate) dataless_logical_bytes: u64,
}

pub(crate) fn emit_tree(old: &ScanTree, root_plan: Plan<'_>) -> EmitOutput {
    let mut ctx = EmitCtx {
        out: EmitOutput {
            nodes: Vec::with_capacity(old.nodes.len()),
            names: String::with_capacity(old.names.len()),
            ..EmitOutput::default()
        },
        queue: VecDeque::new(),
    };
    ctx.emit_plan(old, root_plan, None);
    ctx.drain_bfs(old);
    ctx.out
}

struct EmitCtx<'a> {
    out: EmitOutput,
    queue: VecDeque<(usize, PendingChildren<'a>)>,
}

impl<'a> EmitCtx<'a> {
    fn push_emitted(&mut self, node: FileNode) -> usize {
        self.out.permission_denied_count += u64::from(node.permission_denied);
        if node.kind == NodeKind::File && node.cloud_dataless {
            self.out.dataless_file_count += 1;
            self.out.dataless_logical_bytes = self
                .out
                .dataless_logical_bytes
                .saturating_add(node.logical_size);
        }
        let idx = self.out.nodes.len();
        self.out.nodes.push(node);
        idx
    }

    fn push_verbatim(&mut self, old: &ScanTree, old_id: NodeId, parent: Option<NodeId>) {
        let Some(src) = old.node(old_id) else {
            return;
        };
        let (name_offset, name_len) = push_name(old.name(old_id), &mut self.out.names);
        let idx = self.push_emitted(FileNode {
            parent,
            children_start: 0,
            children_len: 0,
            name_offset,
            name_len,
            deleted: false,
            ..*src
        });
        if src.children_len > 0 {
            self.queue
                .push_back((idx, PendingChildren::Verbatim(old_id)));
        }
    }

    fn emit_plan(&mut self, old: &ScanTree, plan: Plan<'a>, parent: Option<NodeId>) {
        match plan {
            Plan::Verbatim(old_id) => self.push_verbatim(old, old_id, parent),
            Plan::Rebuilt(node) => {
                let (name_offset, name_len) = push_name(node.name, &mut self.out.names);
                let idx = self.push_emitted(FileNode {
                    parent,
                    children_start: 0,
                    children_len: 0,
                    name_offset,
                    name_len,
                    physical_size: node.physical_size,
                    logical_size: node.logical_size,
                    file_count: node.file_count,
                    dir_count: node.dir_count,
                    modified_epoch: node.modified_epoch,
                    kind: node.kind,
                    category: node.category,
                    permission_denied: node.permission_denied,
                    deleted: false,
                    cloud_dataless: node.cloud_dataless,
                });
                if !node.children.is_empty() {
                    self.queue
                        .push_back((idx, PendingChildren::Rebuilt(node.children)));
                }
            }
        }
    }

    fn drain_bfs(&mut self, old: &ScanTree) {
        while let Some((parent_idx, pending)) = self.queue.pop_front() {
            let start = u32::try_from(self.out.nodes.len()).unwrap_or(u32::MAX);
            let parent_id = Some(NodeId(u32::try_from(parent_idx).unwrap_or(0)));
            match pending {
                PendingChildren::Verbatim(old_parent_id) => {
                    for old_child_id in old.child_ids(old_parent_id) {
                        self.push_verbatim(old, old_child_id, parent_id);
                    }
                }
                PendingChildren::Rebuilt(children) => {
                    for child in children {
                        self.emit_plan(old, child, parent_id);
                    }
                }
            }
            let end = u32::try_from(self.out.nodes.len()).unwrap_or(u32::MAX);
            if let Some(parent_node) = self.out.nodes.get_mut(parent_idx) {
                parent_node.children_start = start;
                parent_node.children_len = end.saturating_sub(start);
            }
        }
    }
}
