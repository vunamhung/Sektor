use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use sektor_core::{
    BloatCategory, BloatFinding, BloatSafety, IndexMeta, NodeId, NodeKind, RawTreeNode, ScanStats,
    ScanTree, pack_tree,
};
use sektor_infra::IndexStore;

use super::{rebind_collector_items, rebind_focused_node};
use crate::live_sync_worker::{load_cached_with_bloat, rebind_selected_bloat};
use crate::state::CollectorItem;

fn raw_dir(name: &str, children: Vec<RawTreeNode>) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 0,
        permission_denied: false,
        cloud_dataless: false,
        children,
    }
}

fn raw_file(name: &str, size: u64) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::File,
        physical_size: size,
        logical_size: size,
        modified_epoch: 0,
        permission_denied: false,
        cloud_dataless: false,
        children: Vec::new(),
    }
}

fn sample_tree() -> ScanTree {
    let root = raw_dir(
        "root",
        vec![
            raw_dir(
                "projects",
                vec![
                    raw_dir("sektor", vec![raw_file("main.rs", 4_096)]),
                    raw_file("notes.txt", 1_024),
                ],
            ),
            raw_file("readme.md", 512),
        ],
    );
    pack_tree(PathBuf::from("/workspace"), root, ScanStats::default())
}

#[test]
fn test_rebind_focused_node_exact_match() {
    let tree = sample_tree();
    let expected = tree.find_rel_path("projects/sektor").expect("sektor dir");
    assert_eq!(rebind_focused_node(&tree, "projects/sektor"), expected);
}

#[test]
fn test_rebind_focused_node_falls_back_to_surviving_parent() {
    let tree = sample_tree();
    let expected = tree.find_rel_path("projects").expect("projects dir");
    assert_eq!(
        rebind_focused_node(&tree, "projects/deleted_repo/nested"),
        expected
    );
    // When a directory is replaced by a regular file, focus falls back to its parent directory.
    assert_eq!(rebind_focused_node(&tree, "projects/notes.txt"), expected);
}

#[test]
fn test_rebind_focused_node_falls_back_to_root() {
    let tree = sample_tree();
    assert_eq!(
        rebind_focused_node(&tree, "vanished/deep/dir"),
        tree.root_id()
    );
    assert_eq!(rebind_focused_node(&tree, ""), tree.root_id());
}

#[test]
fn test_rebind_collector_items_updates_ids_sizes_and_drops_deleted() {
    let tree = sample_tree();
    let sektor_id = tree.find_rel_path("projects/sektor").expect("sektor");
    let notes_id = tree.find_rel_path("projects/notes.txt").expect("notes");

    let mut items = vec![
        CollectorItem {
            node_id: NodeId(999),
            path: PathBuf::from("/workspace/projects/sektor"),
            label: "sektor".to_owned(),
            physical_size: 123,
        },
        CollectorItem {
            node_id: NodeId(998),
            path: PathBuf::from("/workspace/projects/gone.log"),
            label: "gone.log".to_owned(),
            physical_size: 9_999,
        },
        CollectorItem {
            node_id: NodeId(997),
            path: PathBuf::from("/workspace/projects/notes.txt"),
            label: "notes.txt".to_owned(),
            physical_size: 50,
        },
        CollectorItem {
            node_id: NodeId(996),
            path: PathBuf::from("/other/outside.bin"),
            label: "outside.bin".to_owned(),
            physical_size: 777,
        },
    ];

    rebind_collector_items(&tree, &mut items);

    assert_eq!(items.len(), 2);
    assert_eq!(items[0].node_id, sektor_id);
    assert_eq!(items[0].physical_size, 4_096);
    assert_eq!(items[1].node_id, notes_id);
    assert_eq!(items[1].physical_size, 1_024);
}

#[test]
fn test_load_cached_with_bloat_rejects_deleted_root_dir() {
    let base = std::env::temp_dir().join(format!("sektor_ui_deleted_root_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let store_dir = base.join("indexes");
    let root_dir = base.join("victim");
    fs::create_dir_all(&root_dir).expect("create root dir");
    let canon_root = fs::canonicalize(&root_dir).expect("canonicalize root");

    let tree = pack_tree(
        canon_root.clone(),
        raw_dir("victim", vec![raw_file("a.bin", 128)]),
        ScanStats::default(),
    );
    let store = IndexStore::new(store_dir);
    store
        .save_tree(&tree, IndexMeta::default())
        .expect("save index");
    assert!(load_cached_with_bloat(&store, &canon_root).is_some());

    fs::remove_dir_all(&canon_root).expect("remove root dir");
    assert!(load_cached_with_bloat(&store, &canon_root).is_none());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_rebind_selected_bloat_tracks_path_across_compaction() {
    let finding = |id: u32, rel: &str| BloatFinding {
        node_id: NodeId(id),
        path: PathBuf::from(format!("/ws/{rel}")),
        relative_path: rel.to_owned(),
        rule_name: "Node Modules".to_owned(),
        category: BloatCategory::NodeJs,
        safety: BloatSafety::Safe,
        reclaimable_bytes: 1_024,
    };
    let old = vec![finding(5, "a/node_modules"), finding(9, "b/target")];
    let new = vec![finding(12, "b/target"), finding(42, "a/node_modules")];
    let selected = HashSet::from([NodeId(5), NodeId(99)]);

    let rebound = rebind_selected_bloat(&old, &selected, &new);
    assert_eq!(rebound, HashSet::from([NodeId(42)]));
}
