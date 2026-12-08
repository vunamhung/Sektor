use std::f32::consts::{FRAC_PI_2, TAU};

use crate::category::FileCategory;
use crate::tree::{NodeId, ScanTree};

const SUNBURST_MIN_SHARE: f32 = 0.015;
const SUNBURST_MAX_RING_ARCS: usize = 120;

/// One annular wedge in the concentric Sunburst visualization.
#[derive(Debug, Clone, PartialEq)]
pub struct SunburstArc {
    pub node_id: Option<NodeId>,
    pub label: String,
    pub category: FileCategory,
    pub depth: u8,
    pub start_angle: f32,
    pub end_angle: f32,
    pub physical_size: u64,
    pub is_smaller_group: bool,
}

/// Builds concentric Sunburst arcs up to `max_depth` rings around `root`.
#[must_use]
pub fn compute_sunburst(tree: &ScanTree, root: NodeId, max_depth: u8) -> Vec<SunburstArc> {
    let mut arcs = Vec::new();
    let Some(root_node) = tree.node(root) else {
        return arcs;
    };
    if root_node.physical_size == 0 || max_depth == 0 {
        return arcs;
    }

    let mut ring_counts = vec![0usize; usize::from(max_depth) + 1];
    let mut queue = vec![(root, 1u8, 0.0_f32, TAU)];
    let mut head = 0usize;

    while head < queue.len() {
        let (parent_id, depth, start_ang, end_ang) = queue[head];
        head += 1;
        let sweep = end_ang - start_ang;
        if sweep <= 0.005 || depth > max_depth {
            continue;
        }
        let Some(parent_node) = tree.node(parent_id) else {
            continue;
        };
        let parent_bytes = parent_node.physical_size;
        if parent_bytes == 0 {
            continue;
        }

        let mut cursor = start_ang;
        let mut smaller_bytes = 0u64;
        for child_id in tree.child_ids(parent_id) {
            let Some(child) = tree.node(child_id) else {
                continue;
            };
            if child.deleted || child.physical_size == 0 {
                continue;
            }
            let frac = child.physical_size as f32 / parent_bytes as f32;
            let child_sweep = sweep * frac;
            if frac < SUNBURST_MIN_SHARE
                || ring_counts[usize::from(depth)] >= SUNBURST_MAX_RING_ARCS
            {
                smaller_bytes = smaller_bytes.saturating_add(child.physical_size);
                continue;
            }
            let child_end = (cursor + child_sweep).min(end_ang);
            arcs.push(SunburstArc {
                node_id: Some(child_id),
                label: tree.name(child_id).to_owned(),
                category: child.category,
                depth,
                start_angle: cursor,
                end_angle: child_end,
                physical_size: child.physical_size,
                is_smaller_group: false,
            });
            ring_counts[usize::from(depth)] += 1;
            if depth < max_depth && child.children_len > 0 {
                queue.push((child_id, depth + 1, cursor, child_end));
            }
            cursor = child_end;
        }

        if smaller_bytes > 0 && cursor < end_ang - 0.004 {
            let frac = smaller_bytes as f32 / parent_bytes as f32;
            let end = (cursor + sweep * frac).min(end_ang);
            if end > cursor + 0.004 {
                arcs.push(SunburstArc {
                    node_id: None,
                    label: "Smaller items".to_owned(),
                    category: FileCategory::Other,
                    depth,
                    start_angle: cursor,
                    end_angle: end,
                    physical_size: smaller_bytes,
                    is_smaller_group: true,
                });
            }
        }
    }

    arcs
}

/// Polar hit-test returning the index into `arcs` for pointer offset `(dx, dy)` from center.
#[must_use]
pub fn hit_test_sunburst(
    arcs: &[SunburstArc],
    dx: f32,
    dy: f32,
    inner_radius: f32,
    ring_width: f32,
) -> Option<usize> {
    if ring_width <= 0.0 {
        return None;
    }
    let dist = dx.hypot(dy);
    if dist < inner_radius {
        return None;
    }
    let ring_f = ((dist - inner_radius) / ring_width).floor();
    if ring_f < 0.0 || ring_f > 250.0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let depth = (ring_f as u8).saturating_add(1);

    let mut angle = dy.atan2(dx) + FRAC_PI_2;
    if angle < 0.0 {
        angle += TAU;
    }
    arcs.iter()
        .position(|a| a.depth == depth && angle >= a.start_angle && angle <= a.end_angle)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::tree::{NodeKind, ScanStats};
    use crate::tree_pack::{RawTreeNode, pack_tree};

    #[test]
    fn test_sunburst_arcs_and_polar_hit_test() {
        let root = RawTreeNode {
            name: "root".to_owned(),
            kind: NodeKind::Directory,
            physical_size: 0,
            logical_size: 0,
            modified_epoch: 0,
            permission_denied: false,
            cloud_dataless: false,
            children: vec![
                RawTreeNode {
                    name: "big.bin".to_owned(),
                    kind: NodeKind::File,
                    physical_size: 700,
                    logical_size: 700,
                    modified_epoch: 0,
                    permission_denied: false,
                    cloud_dataless: false,
                    children: vec![],
                },
                RawTreeNode {
                    name: "mid.mp4".to_owned(),
                    kind: NodeKind::File,
                    physical_size: 295,
                    logical_size: 295,
                    modified_epoch: 0,
                    permission_denied: false,
                    cloud_dataless: false,
                    children: vec![],
                },
                RawTreeNode {
                    name: "tiny.txt".to_owned(),
                    kind: NodeKind::File,
                    physical_size: 5,
                    logical_size: 5,
                    modified_epoch: 0,
                    permission_denied: false,
                    cloud_dataless: false,
                    children: vec![],
                },
            ],
        };
        let tree = pack_tree(PathBuf::from("/"), root, ScanStats::default());
        let arcs = compute_sunburst(&tree, tree.root_id(), 3);
        assert_eq!(arcs.len(), 3);
        assert!(arcs[2].is_smaller_group);
        assert_eq!(hit_test_sunburst(&arcs, 60.0, 0.0, 40.0, 30.0), Some(0));
        assert_eq!(hit_test_sunburst(&arcs, 10.0, 0.0, 40.0, 30.0), None);
    }
}
