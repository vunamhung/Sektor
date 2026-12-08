use std::path::PathBuf;

use crate::category::FileCategory;
use crate::tree::{NodeId, NodeKind, ScanStats, ScanTree};
use crate::tree_pack::{RawTreeNode, pack_tree};

fn file(name: &str, size: u64) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::File,
        physical_size: size,
        logical_size: size,
        modified_epoch: 10,
        permission_denied: false,
        cloud_dataless: false,
        children: vec![],
    }
}

fn dir(name: &str, children: Vec<RawTreeNode>) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 20,
        permission_denied: false,
        cloud_dataless: false,
        children,
    }
}

fn sample_tree() -> ScanTree {
    let root = dir(
        "root",
        vec![
            file("small.txt", 100),
            dir(
                "videos",
                vec![
                    file("clip.mp4", 5_000),
                    dir("nested", vec![file("raw.mov", 2_000)]),
                ],
            ),
        ],
    );
    pack_tree(PathBuf::from("/tmp/root"), root, ScanStats::default())
}

#[test]
fn test_pack_tree_sorts_children_and_rolls_up_sizes() {
    let tree = sample_tree();
    assert_eq!(tree.stats.total_physical_bytes, 7_100);
    assert_eq!(tree.stats.file_count, 3);
    assert_eq!(tree.stats.dir_count, 3);
    let kids: Vec<_> = tree.child_ids(tree.root_id()).collect();
    assert_eq!(kids.len(), 2);
    assert_eq!(tree.name(kids[0]), "videos");
    assert_eq!(tree.name(kids[1]), "small.txt");
    assert_eq!(
        tree.node(kids[0]).map(|n| n.category),
        Some(FileCategory::Media)
    );
    assert_eq!(
        tree.node(tree.root_id()).map(|n| n.category),
        Some(FileCategory::Media)
    );
}

#[test]
fn test_mark_deleted_marks_descendants_updates_stats_and_prevents_double_sub() {
    let mut tree = sample_tree();
    let videos_id = tree.child_ids(tree.root_id()).next().expect("videos");
    let videos_children: Vec<_> = tree.child_ids(videos_id).collect();
    let clip_id = videos_children[0];
    let nested_id = videos_children[1];
    let raw_id = tree.child_ids(nested_id).next().expect("raw.mov");

    tree.mark_deleted(videos_id);

    assert!(tree.node(videos_id).is_some_and(|n| n.deleted));
    assert!(tree.node(clip_id).is_some_and(|n| n.deleted));
    assert!(tree.node(nested_id).is_some_and(|n| n.deleted));
    assert!(tree.node(raw_id).is_some_and(|n| n.deleted));
    assert_eq!(
        tree.node(tree.root_id()).map(|n| n.physical_size),
        Some(100)
    );
    assert_eq!(tree.node(tree.root_id()).map(|n| n.file_count), Some(1));
    assert_eq!(tree.node(tree.root_id()).map(|n| n.dir_count), Some(1));
    assert_eq!(tree.stats.total_physical_bytes, 100);
    assert_eq!(tree.stats.total_logical_bytes, 100);
    assert_eq!(tree.stats.file_count, 1);
    assert_eq!(tree.stats.dir_count, 1);

    // Deleting a descendant or the parent again must be a no-op (no double subtraction).
    tree.mark_deleted(clip_id);
    tree.mark_deleted(raw_id);
    tree.mark_deleted(nested_id);
    tree.mark_deleted(videos_id);
    tree.mark_deleted(NodeId(9_999));

    assert_eq!(
        tree.node(tree.root_id()).map(|n| n.physical_size),
        Some(100)
    );
    assert_eq!(tree.stats.total_physical_bytes, 100);
    assert_eq!(tree.stats.file_count, 1);
    assert_eq!(tree.stats.dir_count, 1);
}

#[test]
fn test_mark_deleted_child_then_parent_does_not_double_sub() {
    let mut tree = sample_tree();
    let videos_id = tree.child_ids(tree.root_id()).next().expect("videos");
    let clip_id = tree.child_ids(videos_id).next().expect("clip.mp4");

    tree.mark_deleted(clip_id);
    assert_eq!(tree.stats.total_physical_bytes, 2_100);
    assert_eq!(tree.stats.file_count, 2);
    assert_eq!(tree.stats.dir_count, 3);

    tree.mark_deleted(videos_id);
    assert_eq!(tree.stats.total_physical_bytes, 100);
    assert_eq!(tree.stats.file_count, 1);
    assert_eq!(tree.stats.dir_count, 1);
}

#[test]
fn test_top_directories_prunes_below_threshold_subtrees() {
    let root = dir(
        "root",
        vec![
            dir("big", vec![dir("inner_big", vec![file("a.bin", 5_000)])]),
            dir("tiny", vec![dir("inner_tiny", vec![file("b.bin", 50)])]),
        ],
    );
    let tree = pack_tree(PathBuf::from("/tmp/root"), root, ScanStats::default());
    let top = tree.top_directories(3, 1_000, 10);
    let paths: Vec<_> = top.iter().map(|d| d.rel_path.as_str()).collect();
    assert_eq!(paths, vec!["big", "big/inner_big"]);
}

#[test]
fn test_pack_tree_and_mark_deleted_track_dataless_stats() {
    let mut cloud = file("icloud.mov", 0);
    cloud.logical_size = 25_000;
    cloud.cloud_dataless = true;
    let root = dir(
        "root",
        vec![dir("docs", vec![cloud]), file("local.txt", 400)],
    );
    let mut tree = pack_tree(PathBuf::from("/tmp/root"), root, ScanStats::default());
    assert_eq!(tree.stats.dataless_file_count, 1);
    assert_eq!(tree.stats.dataless_logical_bytes, 25_000);

    let docs = tree.find_rel_path("docs").expect("docs");
    tree.mark_deleted(docs);
    assert_eq!(tree.stats.dataless_file_count, 0);
    assert_eq!(tree.stats.dataless_logical_bytes, 0);
}

#[test]
fn test_find_rel_path_resolves_root_nested_missing_and_deleted() {
    let mut tree = sample_tree();
    assert_eq!(tree.find_rel_path(""), Some(NodeId(0)));
    let raw = tree.find_rel_path("videos/nested/raw.mov").expect("raw");
    assert_eq!(tree.name(raw), "raw.mov");
    assert_eq!(tree.find_rel_path("videos/missing"), None);
    assert_eq!(tree.find_rel_path("/videos"), None);
    assert_eq!(tree.find_rel_path("videos//nested"), None);

    let nested = tree.find_rel_path("videos/nested").expect("nested");
    tree.mark_deleted(nested);
    assert_eq!(tree.find_rel_path("videos/nested"), None);
    assert_eq!(tree.find_rel_path("videos/nested/raw.mov"), None);
}
