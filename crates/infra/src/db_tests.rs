use std::path::PathBuf;

use sektor_core::{NodeKind, RawTreeNode, ScanStats, ScanTree, pack_tree};

use super::Database;

fn build_tree(root: &str, dirs: &[(&str, u64)], duration_ms: u64) -> ScanTree {
    let children = dirs
        .iter()
        .map(|&(dir_name, size)| RawTreeNode {
            name: dir_name.to_owned(),
            kind: NodeKind::Directory,
            physical_size: 0,
            logical_size: 0,
            modified_epoch: 100,
            permission_denied: false,
            children: vec![RawTreeNode {
                name: "payload.bin".to_owned(),
                kind: NodeKind::File,
                physical_size: size,
                logical_size: size,
                modified_epoch: 100,
                permission_denied: false,
                children: Vec::new(),
            }],
        })
        .collect();
    let raw = RawTreeNode {
        name: "root".to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 100,
        permission_denied: false,
        children,
    };
    let stats = ScanStats {
        duration_ms,
        volume_total_bytes: Some(500_000_000_000),
        volume_free_bytes: Some(120_000_000_000),
        ..ScanStats::default()
    };
    pack_tree(PathBuf::from(root), raw, stats)
}

#[test]
fn test_migrations_are_idempotent() {
    let db = Database::open_in_memory().expect("open in memory");
    {
        let conn = db.conn.lock();
        Database::migrate(&conn).expect("second migration run should succeed");
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("query user_version");
        assert_eq!(version, 1);
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("nested/sektor.db");
    let _first = Database::open(&db_path).expect("first file open");
    let _second = Database::open(&db_path).expect("second file open");
}

#[test]
fn test_save_list_and_load_snapshots() {
    let db = Database::open_in_memory().expect("open in memory");
    let tree_a = build_tree("/Users/alice", &[("Caches", 2_000), ("Docs", 500)], 42);
    let tree_b = build_tree("/Users/bob", &[("Movies", 8_000)], 15);

    let id_a = db
        .save_scan_with_min_dir_bytes(&tree_a, 1_000)
        .expect("save scan a");
    let id_b = db
        .save_scan_with_min_dir_bytes(&tree_b, 1_000)
        .expect("save scan b");

    let all = db.list_scans(None, 10).expect("list all scans");
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, id_b);
    assert_eq!(all[1].id, id_a);
    assert_eq!(all[1].total_physical_bytes, 2_500);
    assert_eq!(all[1].duration_ms, 42);
    assert_eq!(all[1].volume_total_bytes, Some(500_000_000_000));
    assert_eq!(all[1].volume_free_bytes, Some(120_000_000_000));

    let alice_only = db
        .list_scans(Some("/Users/alice"), 10)
        .expect("list filtered scans");
    assert_eq!(alice_only.len(), 1);
    assert_eq!(alice_only[0].id, id_a);

    assert_eq!(db.list_scans(None, 0).expect("zero limit"), Vec::new());

    let snaps = db.load_snapshots(id_a).expect("load snapshots");
    assert_eq!(snaps.len(), 1);
    assert_eq!(snaps[0].rel_path, "Caches");
    assert_eq!(snaps[0].physical_size, 2_000);
    assert_eq!(snaps[0].file_count, 1);

    let default_id = db.save_scan(&tree_a).expect("default min_dir_bytes save");
    assert_eq!(
        db.load_snapshots(default_id).expect("load default snaps"),
        Vec::new()
    );
}

#[test]
fn test_latest_diff_for_root() {
    let db = Database::open_in_memory().expect("open in memory");
    let root = "/Users/alice";

    assert!(
        db.latest_diff_for_root(root)
            .expect("diff with zero scans")
            .is_none()
    );

    let scan1 = build_tree(root, &[("Caches", 1_000), ("OldBuild", 500)], 20);
    let id1 = db
        .save_scan_with_min_dir_bytes(&scan1, 100)
        .expect("save scan 1");

    assert!(
        db.latest_diff_for_root(root)
            .expect("diff with one scan")
            .is_none()
    );

    let scan2 = build_tree(root, &[("Caches", 3_500), ("Models", 4_000)], 25);
    let id2 = db
        .save_scan_with_min_dir_bytes(&scan2, 100)
        .expect("save scan 2");

    let (prev, latest, deltas) = db
        .latest_diff_for_root(root)
        .expect("diff query")
        .expect("should have diff");
    assert_eq!(prev.id, id1);
    assert_eq!(latest.id, id2);
    assert_eq!(deltas.len(), 3);
    assert_eq!(deltas[0].rel_path, "Models");
    assert_eq!(deltas[0].delta_bytes, 4_000);
    assert_eq!(deltas[1].rel_path, "Caches");
    assert_eq!(deltas[1].delta_bytes, 2_500);
    assert_eq!(deltas[2].rel_path, "OldBuild");
    assert_eq!(deltas[2].delta_bytes, -500);
}
