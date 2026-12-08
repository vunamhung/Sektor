use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sektor_core::{
    IndexMeta, IndexedTree, NodeKind, RawTreeNode, ScanStats, encode_index, pack_tree,
};

use super::{IndexStore, canonicalize_or_self};

fn sample_indexed(root: PathBuf, event_id: u64) -> IndexedTree {
    let raw = RawTreeNode {
        name: "root".to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 100,
        permission_denied: false,
        children: vec![RawTreeNode {
            name: "data.bin".to_owned(),
            kind: NodeKind::File,
            physical_size: 4096,
            logical_size: 1234,
            modified_epoch: 101,
            permission_denied: false,
            children: Vec::new(),
        }],
    };
    IndexedTree {
        tree: pack_tree(root, raw, ScanStats::default()),
        meta: IndexMeta {
            saved_at_epoch: 1_700_000_000,
            fsevent_id: event_id,
            stream_uuid: [7u8; 16],
        },
    }
}

#[test]
fn test_save_and_load_roundtrip() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root_dir = tmp.path().join("workspace");
    fs::create_dir(&root_dir).expect("create root");
    let canonical = fs::canonicalize(&root_dir).expect("canonicalize");

    let store = IndexStore::new(tmp.path().join("indexes"));
    let indexed = sample_indexed(canonical.clone(), 42);
    store.save(&indexed).expect("save index");

    let loaded = store
        .load(&root_dir)
        .expect("load index")
        .expect("index should exist");
    assert_eq!(loaded.tree.root_path, canonical);
    assert_eq!(loaded.meta, indexed.meta);
    assert_eq!(loaded.tree.stats.total_physical_bytes, 4096);
    assert_eq!(loaded.tree.stats.file_count, 1);
}

#[test]
fn test_load_missing_returns_none() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = IndexStore::new(tmp.path().join("indexes"));
    assert!(store.load(tmp.path()).expect("load").is_none());
}

#[test]
fn test_load_corrupted_returns_none() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = IndexStore::new(tmp.path().join("indexes"));
    fs::create_dir_all(store.dir()).expect("create store dir");
    let canonical = canonicalize_or_self(tmp.path());
    fs::write(store.file_path(&canonical), b"not-a-valid-index").expect("write garbage");

    assert!(store.load(tmp.path()).expect("load corrupt").is_none());
}

#[test]
fn test_load_mismatched_root_returns_none() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = IndexStore::new(tmp.path().join("indexes"));
    fs::create_dir_all(store.dir()).expect("create store dir");

    let requested = canonicalize_or_self(tmp.path());
    let wrong_root = sample_indexed(PathBuf::from("/some/other/root"), 9);
    fs::write(store.file_path(&requested), encode_index(&wrong_root)).expect("write wrong");

    assert!(store.load(tmp.path()).expect("load mismatch").is_none());
}

#[test]
fn test_save_tree_if_latest_skips_stale_generations() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root_dir = tmp.path().join("workspace");
    fs::create_dir(&root_dir).expect("create root");
    let canonical = fs::canonicalize(&root_dir).expect("canonicalize");

    let store = IndexStore::new(tmp.path().join("indexes"));
    let gen_counter = Arc::new(AtomicU64::new(2));
    let older = sample_indexed(canonical.clone(), 10);
    let newer = sample_indexed(canonical.clone(), 20);

    // Pre-encode check: expected_gen (1) != current (2) -> skipped without writing.
    let wrote_stale = store
        .save_tree_if_latest(&older.tree, older.meta, &gen_counter, 1)
        .expect("skip stale before encode");
    assert!(!wrote_stale);
    assert!(store.load(&root_dir).expect("load").is_none());

    // Matching generation persists normally.
    let wrote_latest = store
        .save_tree_if_latest(&newer.tree, newer.meta, &gen_counter, 2)
        .expect("write latest");
    assert!(wrote_latest);

    // Post-lock check: hold write_lock while a gen-2 writer encodes, bump to gen 3, then unlock.
    let guard = store.write_lock.lock();
    let store_bg = store.clone();
    let gen_bg = Arc::clone(&gen_counter);
    let stale_after_encode = sample_indexed(canonical, 15);
    let handle = std::thread::spawn(move || {
        store_bg.save_tree_if_latest(
            &stale_after_encode.tree,
            stale_after_encode.meta,
            &gen_bg,
            2,
        )
    });
    std::thread::sleep(std::time::Duration::from_millis(15));
    gen_counter.store(3, Ordering::Release);
    drop(guard);

    assert!(!handle.join().expect("join").expect("post-lock stale skip"));
    let loaded = store
        .load(&root_dir)
        .expect("load final")
        .expect("index exists");
    assert_eq!(loaded.meta.fsevent_id, 20);
}
