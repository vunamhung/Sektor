use std::collections::HashMap;
use std::path::PathBuf;

use crate::category::FileCategory;
use crate::tree::{NodeId, NodeKind, ScanStats, ScanTree};
use crate::tree_index::{IndexMeta, IndexedTree, decode_index, encode_index};
use crate::tree_pack::{RawTreeNode, pack_tree};
use crate::tree_patch::{DirPatch, patch_tree};

fn file(name: &str, phys: u64, logi: u64) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::File,
        physical_size: phys,
        logical_size: logi,
        modified_epoch: 100,
        permission_denied: false,
        children: Vec::new(),
    }
}

fn dir(name: &str, denied: bool, children: Vec<RawTreeNode>) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 200,
        permission_denied: denied,
        children,
    }
}

fn sample_tree() -> ScanTree {
    let root = dir(
        "root",
        false,
        vec![
            dir(
                "projects",
                false,
                vec![
                    dir(
                        "alpha",
                        false,
                        vec![file("lib.rs", 300, 280), file("old.log", 200, 200)],
                    ),
                    dir("beta", false, vec![file("movie.mp4", 1_000, 950)]),
                ],
            ),
            dir(
                "untouched",
                false,
                vec![dir("deep", false, vec![file("archive.zip", 800, 800)])],
            ),
            dir("locked", true, vec![]),
        ],
    );
    let stats = ScanStats {
        permission_denied_count: 1,
        hardlink_deduped_count: 2,
        hardlink_saved_bytes: 4_096,
        volume_total_bytes: Some(1_000_000),
        volume_free_bytes: Some(250_000),
        hidden_space_bytes: Some(10_000),
        ..ScanStats::default()
    };
    pack_tree(PathBuf::from("/tmp/root"), root, stats)
}

fn assert_arena_invariants(tree: &ScanTree) {
    assert!(!tree.nodes.is_empty(), "tree must have root");
    assert_eq!(tree.nodes[0].parent, None);
    let mut denied_total = 0u64;
    for (idx, node) in tree.nodes.iter().enumerate() {
        let id = NodeId(u32::try_from(idx).expect("u32 idx"));
        assert!(!node.deleted, "patched tree must strip tombstones");
        denied_total += u64::from(node.permission_denied);
        assert_eq!(tree.find_rel_path(&tree.relative_path(id)), Some(id));

        let kids: Vec<_> = tree.child_ids(id).collect();
        assert_eq!(kids.len(), node.children_len as usize);
        let mut prev_phys = u64::MAX;
        let (mut sp, mut sl, mut sf, mut sd) = (0u64, 0u64, 0u32, 1u32);
        for cid in kids {
            let child = tree.node(cid).expect("valid child");
            assert_eq!(child.parent, Some(id));
            assert!(child.physical_size <= prev_phys);
            prev_phys = child.physical_size;
            sp += child.physical_size;
            sl += child.logical_size;
            sf += child.file_count;
            sd += child.dir_count;
        }
        if node.kind == NodeKind::Directory {
            assert_eq!((node.physical_size, node.logical_size), (sp, sl));
            assert_eq!((node.file_count, node.dir_count), (sf, sd));
        }
    }
    let root = &tree.nodes[0];
    assert_eq!(tree.stats.total_physical_bytes, root.physical_size);
    assert_eq!(tree.stats.total_logical_bytes, root.logical_size);
    assert_eq!(tree.stats.file_count, u64::from(root.file_count));
    assert_eq!(tree.stats.dir_count, u64::from(root.dir_count));
    assert_eq!(tree.stats.permission_denied_count, denied_total);
}

#[test]
fn test_find_rel_path_resolves_root_nested_missing_and_deleted() {
    let mut tree = sample_tree();
    assert_eq!(tree.find_rel_path(""), Some(NodeId(0)));
    let zip = tree
        .find_rel_path("untouched/deep/archive.zip")
        .expect("zip");
    assert_eq!(tree.name(zip), "archive.zip");
    assert_eq!(tree.find_rel_path("untouched/missing"), None);
    assert_eq!(tree.find_rel_path("/untouched"), None);
    assert_eq!(tree.find_rel_path("untouched//deep"), None);

    let deep = tree.find_rel_path("untouched/deep").expect("deep");
    tree.mark_deleted(deep);
    assert_eq!(tree.find_rel_path("untouched/deep"), None);
    assert_eq!(tree.find_rel_path("untouched/deep/archive.zip"), None);
}

#[test]
fn test_patch_leaf_dir_rolls_up_sizes_sorts_and_updates_category() {
    let old = sample_tree();
    let alpha_id = old.find_rel_path("projects/alpha").expect("alpha");
    let patches = HashMap::from([(
        alpha_id,
        DirPatch {
            kept_subtrees: Vec::new(),
            fresh_children: vec![file("lib.rs", 2_500, 2_400), file("extra.rs", 400, 350)],
            permission_denied: false,
            modified_epoch: Some(999),
        },
    )]);

    let next = patch_tree(&old, &patches);
    assert_arena_invariants(&next);

    let alpha = next
        .node(next.find_rel_path("projects/alpha").expect("alpha"))
        .expect("node");
    assert_eq!((alpha.physical_size, alpha.logical_size), (2_900, 2_750));
    assert_eq!((alpha.file_count, alpha.modified_epoch), (2, 999));
    assert_eq!(alpha.category, FileCategory::Code);
    assert_eq!(next.find_rel_path("projects/alpha/old.log"), None);

    let proj_id = next.find_rel_path("projects").expect("projects");
    let proj_kids: Vec<_> = next.child_ids(proj_id).map(|id| next.name(id)).collect();
    assert_eq!(proj_kids, vec!["alpha", "beta"]);
    assert_eq!(
        next.node(proj_id).map(|n| n.category),
        Some(FileCategory::Code)
    );
    assert_eq!(next.stats.total_physical_bytes, 4_700);
    assert_eq!(next.stats.file_count, 4);
    assert_eq!(next.stats.volume_total_bytes, Some(1_000_000));
    assert_eq!(next.stats.hardlink_deduped_count, 2);
}

#[test]
fn test_patch_keeps_untouched_sibling_and_applies_nested_patch_simultaneously() {
    let old = sample_tree();
    let projects_id = old.find_rel_path("projects").expect("projects");
    let alpha_id = old.find_rel_path("projects/alpha").expect("alpha");
    let beta_id = old.find_rel_path("projects/beta").expect("beta");

    let patches = HashMap::from([
        (
            projects_id,
            DirPatch {
                kept_subtrees: vec![alpha_id, beta_id],
                fresh_children: vec![file("readme.md", 600, 600)],
                permission_denied: false,
                modified_epoch: None,
            },
        ),
        (
            beta_id,
            DirPatch {
                kept_subtrees: Vec::new(),
                fresh_children: vec![file("clip.mp4", 4_000, 3_800)],
                permission_denied: false,
                modified_epoch: Some(777),
            },
        ),
    ]);

    let next = patch_tree(&old, &patches);
    assert_arena_invariants(&next);
    assert!(next.find_rel_path("projects/readme.md").is_some());
    assert!(next.find_rel_path("projects/beta/clip.mp4").is_some());
    assert_eq!(next.find_rel_path("projects/beta/movie.mp4"), None);
    assert!(next.find_rel_path("projects/alpha/lib.rs").is_some());
    let zip = next
        .find_rel_path("untouched/deep/archive.zip")
        .expect("zip");
    assert_eq!(
        next.full_path(zip),
        PathBuf::from("/tmp/root/untouched/deep/archive.zip")
    );
    assert_eq!(next.stats.total_physical_bytes, 5_900);
}

#[test]
fn test_patch_removes_dir_toggles_permission_denied_and_compacts_tombstones() {
    let mut old = sample_tree();
    let untouched_id = old.find_rel_path("untouched").expect("untouched");
    let projects_id = old.find_rel_path("projects").expect("projects");
    old.mark_deleted(old.find_rel_path("untouched/deep").expect("deep"));

    let patches = HashMap::from([
        (
            old.root_id(),
            DirPatch {
                kept_subtrees: vec![projects_id, untouched_id],
                fresh_children: Vec::new(),
                permission_denied: false,
                modified_epoch: None,
            },
        ),
        (
            projects_id,
            DirPatch {
                kept_subtrees: Vec::new(),
                fresh_children: Vec::new(),
                permission_denied: true,
                modified_epoch: Some(500),
            },
        ),
    ]);

    let next = patch_tree(&old, &patches);
    assert_arena_invariants(&next);
    assert_eq!(next.find_rel_path("locked"), None);
    assert_eq!(next.find_rel_path("untouched/deep"), None);
    assert_eq!((next.stats.dir_count, next.stats.file_count), (3, 0));
    assert_eq!(next.stats.permission_denied_count, 1);

    let bytes = encode_index(&IndexedTree {
        tree: next.clone(),
        meta: IndexMeta::default(),
    });
    let decoded = decode_index(&bytes).expect("patched tree must roundtrip");
    assert_eq!(decoded.tree.nodes, next.nodes);
    assert_eq!(decoded.tree.names, next.names);
}
