use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use sektor_core::{FileNode, IndexedTree, NodeId, NodeKind, ScanTree};
use sektor_platform::FsDirtyDir;

use super::{CacheSyncOutcome, IncrementalResult, apply_dirty_dirs, sync_cached_index};
use crate::index_store::IndexStore;
use crate::scanner::{make_index_meta, scan_blocking};

fn stats_key(tree: &ScanTree) -> (u64, u64, u64, u64, u64) {
    let s = &tree.stats;
    (
        s.total_physical_bytes,
        s.total_logical_bytes,
        s.file_count,
        s.dir_count,
        s.permission_denied_count,
    )
}

const fn node_key(n: &FileNode) -> (NodeKind, u64, u64, u32, u32) {
    (
        n.kind,
        n.physical_size,
        n.logical_size,
        n.file_count,
        n.dir_count,
    )
}

fn dirty_dir(base: &Path, rel: &str, recursive: bool) -> FsDirtyDir {
    FsDirtyDir {
        path: base.join(rel),
        recursive,
    }
}

fn assert_tree_parity(actual: &ScanTree, expected: &ScanTree, check_paths: &[&str]) {
    assert_eq!(actual.root_path, expected.root_path);
    assert_eq!(stats_key(actual), stats_key(expected));
    assert_subtree_order_parity(actual, actual.root_id(), expected, expected.root_id());

    for &rel in check_paths {
        let (a_id, e_id) = (actual.find_rel_path(rel), expected.find_rel_path(rel));
        assert_eq!(
            a_id.is_some(),
            e_id.is_some(),
            "presence mismatch for {rel}"
        );
        if let (Some(aid), Some(eid)) = (a_id, e_id) {
            assert_eq!(
                node_key(actual.node(aid).expect("node")),
                node_key(expected.node(eid).expect("node")),
                "node mismatch for {rel}"
            );
        }
    }
}

fn collect_children(t: &ScanTree, id: NodeId) -> Vec<(&str, u64, NodeId)> {
    t.child_ids(id)
        .map(|cid| (t.name(cid), t.node(cid).map_or(0, |n| n.physical_size), cid))
        .collect()
}

fn assert_subtree_order_parity(actual: &ScanTree, aid: NodeId, expected: &ScanTree, eid: NodeId) {
    let (a_kids, e_kids) = (
        collect_children(actual, aid),
        collect_children(expected, eid),
    );
    assert_eq!(a_kids.len(), e_kids.len());
    for pair in a_kids.windows(2) {
        assert!(pair[0].1 >= pair[1].1);
    }
    for (name, phys, child_aid) in &a_kids {
        let (_, e_phys, child_eid) = e_kids
            .iter()
            .find(|(e_name, _, _)| e_name == name)
            .unwrap_or_else(|| panic!("missing expected child {name}"));
        assert_eq!(phys, e_phys);
        assert_subtree_order_parity(actual, *child_aid, expected, *child_eid);
    }
}

fn write_sized(path: &Path, byte: u8, len: usize) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parents");
    }
    fs::write(path, vec![byte; len]).expect("write file");
}

#[test]
fn test_incremental_patch_matches_full_rescan_parity() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();

    write_sized(&root.join("a/existing.txt"), b'a', 5_000);
    write_sized(&root.join("b/grow.bin"), b'b', 4_096);
    write_sized(&root.join("b/nested/inner.bin"), b'i', 2_048);
    write_sized(&root.join("c/remove_me.bin"), b'c', 12_000);
    write_sized(&root.join("e/untouched/big.bin"), b'e', 65_536);

    let cancel = AtomicBool::new(false);
    let initial = scan_blocking(root, &cancel, None).expect("initial scan");
    let base = &initial.root_path;

    write_sized(&root.join("a/added.bin"), b'x', 20_000);
    write_sized(&root.join("b/grow.bin"), b'b', 32_768);
    write_sized(&root.join("b/nested/inner.bin"), b'i', 18_000);
    fs::remove_dir_all(root.join("c")).expect("delete dir c");
    write_sized(&root.join("d/deep/file.bin"), b'd', 16_384);

    let dirty = [
        dirty_dir(base, "a", false),
        dirty_dir(base, "b", true),
        dirty_dir(base, "c", false),
        dirty_dir(base, "d/deep", false),
    ];
    let IncrementalResult::Patched { tree, summary } =
        apply_dirty_dirs(&initial, &dirty, &[]).expect("apply dirty dirs")
    else {
        panic!("expected Patched result");
    };

    assert_eq!(summary.patched_dirs, 3);
    assert_eq!(summary.rescanned_subtrees, 2);

    let full = scan_blocking(root, &cancel, None).expect("fresh full scan");
    let checks = [
        "",
        "a",
        "a/added.bin",
        "b",
        "b/nested/inner.bin",
        "c",
        "d/deep/file.bin",
        "e/untouched/big.bin",
    ];
    assert_tree_parity(&tree, &full, &checks);
    assert!(tree.find_rel_path("c").is_none());
    assert!(tree.find_rel_path("d/deep/file.bin").is_some());
}

#[test]
fn test_sync_cached_index_returns_miss_when_cached_root_deleted() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let workspace = tmp.path().join("ephemeral_ws");
    write_sized(&workspace.join("hello.txt"), b'h', 1024);

    let store = IndexStore::new(tmp.path().join("indexes"));
    let cancel = AtomicBool::new(false);
    let tree = scan_blocking(&workspace, &cancel, None).expect("scan");
    let canonical_ws = tree.root_path.clone();
    store
        .save_tree(&tree, make_index_meta(None))
        .expect("save cached tree");

    fs::remove_dir_all(&canonical_ws).expect("delete cached root");
    assert!(store.load(&canonical_ws).expect("load").is_some());
    assert!(matches!(
        sync_cached_index(&canonical_ws, &store, &[]).expect("sync deleted root"),
        CacheSyncOutcome::Miss
    ));
}

#[test]
fn test_sync_cached_index_miss_and_zero_cursor() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let workspace = tmp.path().join("ws");
    write_sized(&workspace.join("hello.txt"), b'h', 1024);

    let store = IndexStore::new(tmp.path().join("indexes"));
    assert!(matches!(
        sync_cached_index(&workspace, &store, &[]).expect("sync miss"),
        CacheSyncOutcome::Miss
    ));

    let cancel = AtomicBool::new(false);
    let tree = scan_blocking(&workspace, &cancel, None).expect("scan");
    store
        .save(&IndexedTree {
            tree,
            meta: make_index_meta(None),
        })
        .expect("save");

    let outcome = sync_cached_index(&workspace, &store, &[]).expect("sync zero cursor");
    #[cfg(target_os = "macos")]
    assert!(matches!(outcome, CacheSyncOutcome::Stale { .. }));
    #[cfg(not(target_os = "macos"))]
    assert!(matches!(outcome, CacheSyncOutcome::CachedNoWatcher { .. }));
}

#[cfg(target_os = "macos")]
#[test]
fn test_macos_fsevents_sync_cached_index_catches_up_and_watcher_starts() {
    use super::start_live_watcher;
    use crate::scanner::scan_blocking_with_cursor;

    let tmp = tempfile::tempdir().expect("tempdir");
    let workspace = tmp.path().join("ws");
    write_sized(&workspace.join("sub/initial.bin"), b'1', 8_192);
    write_sized(&workspace.join("untouched/keep.bin"), b'2', 16_384);

    let store = IndexStore::new(tmp.path().join("indexes"));
    let cancel = AtomicBool::new(false);
    let (tree, cursor) = scan_blocking_with_cursor(&workspace, &cancel, None).expect("scan");
    let cursor = cursor.expect("macOS should provide FSEvents cursor");
    store
        .save(&IndexedTree {
            tree,
            meta: make_index_meta(Some(cursor)),
        })
        .expect("save cached index");

    write_sized(&workspace.join("sub/fresh.bin"), b'3', 24_576);
    let ignores = [store.dir().to_path_buf()];
    let mut synced_tree = None;
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(120));
        if let CacheSyncOutcome::Patched { indexed, .. } =
            sync_cached_index(&workspace, &store, &ignores).expect("sync")
        {
            synced_tree = Some(indexed.tree);
            break;
        }
    }

    let synced_tree = synced_tree.expect("macOS FSEvents should catch up newly created file");
    let full = scan_blocking(&workspace, &cancel, None).expect("fresh scan");
    let checks = [
        "",
        "sub",
        "sub/initial.bin",
        "sub/fresh.bin",
        "untouched/keep.bin",
    ];
    assert_tree_parity(&synced_tree, &full, &checks);
    assert!(start_live_watcher(&workspace, Some(cursor.event_id)).is_some());
}
