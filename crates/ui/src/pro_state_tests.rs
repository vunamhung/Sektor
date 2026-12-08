use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sektor_core::{
    BloatCategory, BloatFinding, BloatSafety, DuplicateFile, DuplicateGroup, NodeId, NodeKind,
    RawTreeNode, ScanStats, pack_tree,
};

use super::{
    filter_bloat_indices, move_selection, rebind_duplicate_groups, reset_duplicate_fields,
};
use crate::collector_helpers::prune_deleted_duplicates;

fn sample_finding(
    id: u32,
    rule_name: &str,
    relative_path: &str,
    category: BloatCategory,
    safety: BloatSafety,
) -> BloatFinding {
    BloatFinding {
        node_id: NodeId(id),
        path: PathBuf::from(format!("/ws/{relative_path}")),
        relative_path: relative_path.to_owned(),
        rule_name: rule_name.to_owned(),
        category,
        safety,
        reclaimable_bytes: 1_024,
    }
}

#[test]
fn test_filter_bloat_indices_by_safety_and_query() {
    let findings = vec![
        sample_finding(
            1,
            "Node Modules",
            "web/node_modules",
            BloatCategory::NodeJs,
            BloatSafety::Safe,
        ),
        sample_finding(
            2,
            "Cargo Target",
            "api/target",
            BloatCategory::RustCargo,
            BloatSafety::Caution,
        ),
        sample_finding(
            3,
            "HuggingFace Cache",
            "models/hf",
            BloatCategory::AiModels,
            BloatSafety::Review,
        ),
    ];

    assert_eq!(filter_bloat_indices(&findings, None, ""), vec![0, 1, 2]);
    assert_eq!(
        filter_bloat_indices(&findings, Some(BloatSafety::Safe), ""),
        vec![0]
    );
    assert_eq!(
        filter_bloat_indices(&findings, Some(BloatSafety::Caution), ""),
        vec![1]
    );
    assert_eq!(filter_bloat_indices(&findings, None, "  CARGO "), vec![1]);
    assert_eq!(filter_bloat_indices(&findings, None, "models/hf"), vec![2]);
    assert_eq!(filter_bloat_indices(&findings, None, "node.js"), vec![0]);
    assert_eq!(
        filter_bloat_indices(&findings, Some(BloatSafety::Safe), "target"),
        Vec::<usize>::new()
    );
}

#[test]
fn test_move_selection_clamps_and_handles_empty() {
    assert_eq!(move_selection(None, 0, 1), None);
    assert_eq!(move_selection(Some(0), 0, -1), None);

    assert_eq!(move_selection(None, 4, 1), Some(0));
    assert_eq!(move_selection(None, 4, -1), Some(3));

    assert_eq!(move_selection(Some(0), 4, -1), Some(0));
    assert_eq!(move_selection(Some(0), 4, 1), Some(1));
    assert_eq!(move_selection(Some(2), 4, 1), Some(3));
    assert_eq!(move_selection(Some(3), 4, 1), Some(3));
    assert_eq!(move_selection(Some(99), 4, -1), Some(3));
}

fn raw_file(name: &str, size: u64, mtime: i64) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::File,
        physical_size: size,
        logical_size: size,
        modified_epoch: mtime,
        permission_denied: false,
        cloud_dataless: false,
        children: Vec::new(),
    }
}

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

fn dup_file(id: NodeId, path: &str, mtime: i64) -> DuplicateFile {
    DuplicateFile {
        node_id: id,
        relative_path: path.to_owned(),
        modified_epoch: mtime,
    }
}

#[test]
fn test_reset_duplicate_fields_cancels_in_flight_and_clears_state() {
    let flag = Arc::new(AtomicBool::new(false));
    let mut duplicates = vec![DuplicateGroup {
        size_bytes: 2_000_000,
        reclaimable_bytes: 2_000_000,
        files: vec![
            dup_file(NodeId(1), "a.bin", 20),
            dup_file(NodeId(2), "b.bin", 10),
        ],
    }];
    let (mut scanning, mut scanned, mut cancel, mut seq) =
        (true, true, Some(Arc::clone(&flag)), 7u64);

    reset_duplicate_fields(
        &mut duplicates,
        &mut scanning,
        &mut scanned,
        &mut cancel,
        &mut seq,
    );

    assert!(flag.load(Ordering::Acquire));
    assert!(cancel.is_none());
    assert!(!scanning && !scanned);
    assert_eq!(duplicates, Vec::new());
    assert_eq!(seq, 8);
}

#[test]
fn test_prune_deleted_duplicates_recomputes_reclaimable_and_drops_singletons() {
    let root = raw_dir(
        "root",
        vec![
            raw_file("a", 2_000_000, 1),
            raw_file("b", 2_000_000, 1),
            raw_file("c", 2_000_000, 1),
        ],
    );
    let mut tree = pack_tree(PathBuf::from("/root"), root, ScanStats::default());
    let a = tree.find_rel_path("a").expect("a");
    let b = tree.find_rel_path("b").expect("b");
    let c = tree.find_rel_path("c").expect("c");
    let mut groups = vec![DuplicateGroup {
        size_bytes: 2_000_000,
        reclaimable_bytes: 4_000_000,
        files: vec![
            dup_file(a, "a", 30),
            dup_file(b, "b", 20),
            dup_file(c, "c", 10),
        ],
    }];

    tree.mark_deleted(c);
    prune_deleted_duplicates(&tree, &mut groups);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].files.len(), 2);
    assert_eq!(groups[0].reclaimable_bytes, 2_000_000);

    tree.mark_deleted(b);
    prune_deleted_duplicates(&tree, &mut groups);
    assert_eq!(groups, Vec::new());
}

#[test]
fn test_rebind_duplicate_groups_updates_ids_and_drops_stale_entries() {
    let root = raw_dir(
        "root",
        vec![
            raw_file("0_shift", 500, 1),
            raw_file("a", 2_000_000, 30),
            raw_file("b", 2_000_000, 20),
            raw_file("c_resized", 3_000_000, 10),
            raw_file("d_touched", 2_000_000, 99),
            raw_dir("f_now_dir", Vec::new()),
            raw_file("e_keep", 1_500_000, 5),
        ],
    );
    let mut tree = pack_tree(PathBuf::from("/root"), root, ScanStats::default());
    let a_new = tree.find_rel_path("a").expect("a");
    let b_new = tree.find_rel_path("b").expect("b");
    let mut groups = vec![
        DuplicateGroup {
            size_bytes: 2_000_000,
            reclaimable_bytes: 8_000_000,
            files: vec![
                dup_file(NodeId(91), "a", 30),
                dup_file(NodeId(92), "b", 20),
                dup_file(NodeId(93), "c_resized", 10),
                dup_file(NodeId(94), "d_touched", 10),
                dup_file(NodeId(95), "f_now_dir", 10),
                dup_file(NodeId(96), "missing", 10),
            ],
        },
        DuplicateGroup {
            size_bytes: 1_500_000,
            reclaimable_bytes: 1_500_000,
            files: vec![
                dup_file(NodeId(97), "e_keep", 5),
                dup_file(NodeId(98), "e_gone", 5),
            ],
        },
    ];

    rebind_duplicate_groups(&tree, &mut groups);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].reclaimable_bytes, 2_000_000);
    let ids: Vec<NodeId> = groups[0].files.iter().map(|f| f.node_id).collect();
    assert_eq!(ids, vec![a_new, b_new]);

    tree.mark_deleted(b_new);
    rebind_duplicate_groups(&tree, &mut groups);
    assert_eq!(groups, Vec::new());
}
