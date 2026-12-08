use crate::category::FileCategory;
use crate::tree::{NodeId, ScanTree};

const TREEMAP_MIN_SHARE: f32 = 0.005;

/// One normalized `[0..1] x [0..1]` rectangle in the squarified Treemap visualization.
#[derive(Debug, Clone, PartialEq)]
pub struct TreemapRect {
    pub node_id: Option<NodeId>,
    pub label: String,
    pub category: FileCategory,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub physical_size: u64,
    pub is_smaller_group: bool,
}

/// Computes a squarified Treemap over the direct children of `root` in `[0..1] x [0..1]`.
#[must_use]
pub fn compute_treemap(tree: &ScanTree, root: NodeId) -> Vec<TreemapRect> {
    let parent_total = tree.node(root).map_or(0, |n| n.physical_size);
    if parent_total == 0 {
        return Vec::new();
    }

    let mut items: Vec<(Option<NodeId>, String, FileCategory, u64, bool)> = Vec::new();
    let mut total = 0u64;
    let mut smaller = 0u64;

    for cid in tree.child_ids(root) {
        let Some(c) = tree.node(cid) else {
            continue;
        };
        if c.deleted || c.physical_size == 0 {
            continue;
        }
        let share = c.physical_size as f32 / parent_total as f32;
        if share < TREEMAP_MIN_SHARE || items.len() >= 80 {
            smaller = smaller.saturating_add(c.physical_size);
        } else {
            total = total.saturating_add(c.physical_size);
            items.push((
                Some(cid),
                tree.name(cid).to_owned(),
                c.category,
                c.physical_size,
                false,
            ));
        }
    }
    if smaller > 0 {
        total = total.saturating_add(smaller);
        items.push((
            None,
            "Smaller items".to_owned(),
            FileCategory::Other,
            smaller,
            true,
        ));
    }
    if total == 0 || items.is_empty() {
        return Vec::new();
    }

    items.sort_by_key(|item| std::cmp::Reverse(item.3));
    squarify_items(&items, total)
}

fn squarify_items(
    items: &[(Option<NodeId>, String, FileCategory, u64, bool)],
    total: u64,
) -> Vec<TreemapRect> {
    let mut out = Vec::with_capacity(items.len());
    let (mut rx, mut ry, mut rw, mut rh) = (0.0_f32, 0.0_f32, 1.0_f32, 1.0_f32);
    let mut idx = 0usize;
    let mut remaining = total;

    while idx < items.len() && remaining > 0 {
        let horizontal = rw >= rh;
        let short_side = if horizontal { rh } else { rw }.max(1e-5);
        let area_scale = (rw * rh) / remaining as f32;

        let mut row_end = idx + 1;
        let mut row_bytes = items[idx].3;
        let mut best_worst = worst_aspect(
            row_bytes,
            items[idx].3,
            items[idx].3,
            short_side,
            area_scale,
        );

        while row_end < items.len() {
            let next_bytes = row_bytes.saturating_add(items[row_end].3);
            let next_worst = worst_aspect(
                next_bytes,
                items[idx].3,
                items[row_end].3,
                short_side,
                area_scale,
            );
            if next_worst <= best_worst {
                row_bytes = next_bytes;
                best_worst = next_worst;
                row_end += 1;
            } else {
                break;
            }
        }

        let strip_frac = row_bytes as f32 / remaining as f32;
        if horizontal {
            let strip_w = rw * strip_frac;
            let mut cy = ry;
            for item in &items[idx..row_end] {
                let ih = rh * (item.3 as f32 / row_bytes as f32);
                out.push(TreemapRect {
                    node_id: item.0,
                    label: item.1.clone(),
                    category: item.2,
                    x: rx,
                    y: cy,
                    w: strip_w,
                    h: ih,
                    physical_size: item.3,
                    is_smaller_group: item.4,
                });
                cy += ih;
            }
            rx += strip_w;
            rw = (rw - strip_w).max(0.0);
        } else {
            let strip_h = rh * strip_frac;
            let mut cx = rx;
            for item in &items[idx..row_end] {
                let iw = rw * (item.3 as f32 / row_bytes as f32);
                out.push(TreemapRect {
                    node_id: item.0,
                    label: item.1.clone(),
                    category: item.2,
                    x: cx,
                    y: ry,
                    w: iw,
                    h: strip_h,
                    physical_size: item.3,
                    is_smaller_group: item.4,
                });
                cx += iw;
            }
            ry += strip_h;
            rh = (rh - strip_h).max(0.0);
        }

        remaining = remaining.saturating_sub(row_bytes);
        idx = row_end;
    }

    out
}

fn worst_aspect(row_bytes: u64, max_item: u64, min_item: u64, short_side: f32, scale: f32) -> f32 {
    let s = (row_bytes as f32) * scale;
    let max_a = (max_item as f32) * scale;
    let min_a = ((min_item as f32) * scale).max(1e-7);
    let w2 = short_side * short_side;
    let s2 = (s * s).max(1e-7);
    ((w2 * max_a) / s2).max(s2 / (w2 * min_a))
}

/// Hit-tests normalized coordinates `(nx, ny)` in `[0..1] x [0..1]` against `rects`.
#[must_use]
pub fn hit_test_treemap(rects: &[TreemapRect], nx: f32, ny: f32) -> Option<usize> {
    rects
        .iter()
        .position(|r| nx >= r.x && nx <= r.x + r.w && ny >= r.y && ny <= r.y + r.h)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::tree::{NodeKind, ScanStats};
    use crate::tree_pack::{RawTreeNode, pack_tree};

    fn file(name: &str, size: u64) -> RawTreeNode {
        RawTreeNode {
            name: name.to_owned(),
            kind: NodeKind::File,
            physical_size: size,
            logical_size: size,
            modified_epoch: 0,
            permission_denied: false,
            children: vec![],
        }
    }

    #[test]
    fn test_treemap_covers_unit_square() {
        let root = RawTreeNode {
            name: "root".to_owned(),
            kind: NodeKind::Directory,
            physical_size: 0,
            logical_size: 0,
            modified_epoch: 0,
            permission_denied: false,
            children: vec![file("a.bin", 600), file("b.mp4", 400)],
        };
        let tree = pack_tree(PathBuf::from("/"), root, ScanStats::default());
        let rects = compute_treemap(&tree, tree.root_id());
        assert_eq!(rects.len(), 2);
        let area: f32 = rects.iter().map(|r| r.w * r.h).sum();
        assert!((area - 1.0).abs() < 1e-3);
        assert!(hit_test_treemap(&rects, 0.2, 0.5).is_some());
    }

    #[test]
    fn test_treemap_large_smaller_items_group_stays_valid() {
        let mut children = vec![file("a.bin", 100), file("b.mp4", 80), file("c.zip", 60)];
        for i in 0..200 {
            children.push(file(&format!("tiny_{i}.txt"), 4));
        }
        let root = RawTreeNode {
            name: "root".to_owned(),
            kind: NodeKind::Directory,
            physical_size: 0,
            logical_size: 0,
            modified_epoch: 0,
            permission_denied: false,
            children,
        };
        let tree = pack_tree(PathBuf::from("/"), root, ScanStats::default());
        let rects = compute_treemap(&tree, tree.root_id());
        assert_eq!(rects.len(), 4);
        assert!(rects[0].is_smaller_group);
        assert_eq!(rects[0].physical_size, 800);
        for r in &rects {
            assert!(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite());
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.w > 0.0 && r.h > 0.0);
            assert!(r.x + r.w <= 1.0 + 1e-4 && r.y + r.h <= 1.0 + 1e-4);
        }
        let area: f32 = rects.iter().map(|r| r.w * r.h).sum();
        assert!((area - 1.0).abs() < 1e-3);
    }
}
