use std::fs::{self, File};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use sektor_core::{NodeKind, RawTreeNode, ScanStats, pack_tree};

use super::find_duplicate_files;
use crate::scanner::scan_blocking;

fn write_file_with_mtime(path: &Path, bytes: &[u8], epoch_secs: u64) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dir");
    }
    fs::write(path, bytes).expect("write file");
    let file = File::options().write(true).open(path).expect("open file");
    file.set_modified(UNIX_EPOCH + Duration::from_secs(epoch_secs))
        .expect("set mtime");
}

#[test]
fn test_exact_duplicates_sorted_by_reclaimable_and_file_mtime_then_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let payload_a = vec![0xAB; 20_000];
    let payload_b = vec![0xCD; 30_000];

    // 3 copies of 20 KiB -> 40_000 reclaimable (beats 2 copies of 30 KiB -> 30_000).
    write_file_with_mtime(&dir.path().join("z_newest.bin"), &payload_a, 1_700_000_300);
    write_file_with_mtime(&dir.path().join("b_tie.bin"), &payload_a, 1_700_000_200);
    write_file_with_mtime(&dir.path().join("a_tie.bin"), &payload_a, 1_700_000_200);

    write_file_with_mtime(&dir.path().join("sub/big1.bin"), &payload_b, 1_700_000_100);
    write_file_with_mtime(&dir.path().join("big2.bin"), &payload_b, 1_700_000_400);

    let cancel = AtomicBool::new(false);
    let tree = scan_blocking(dir.path(), &cancel, None).expect("scan");
    let groups = find_duplicate_files(&tree, 1_000, 10, &cancel);

    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].size_bytes, 20_000);
    assert_eq!(groups[0].reclaimable_bytes, 40_000);
    let rels_0: Vec<&str> = groups[0]
        .files
        .iter()
        .map(|f| f.relative_path.as_str())
        .collect();
    assert_eq!(rels_0, vec!["z_newest.bin", "a_tie.bin", "b_tie.bin"]);

    assert_eq!(groups[1].size_bytes, 30_000);
    assert_eq!(groups[1].reclaimable_bytes, 30_000);
    let rels_1: Vec<&str> = groups[1]
        .files
        .iter()
        .map(|f| f.relative_path.as_str())
        .collect();
    assert_eq!(rels_1, vec!["big2.bin", "sub/big1.bin"]);
}

#[test]
fn test_same_size_head_diff_and_middle_byte_diff_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = vec![0x42; 24_576];
    let mut head_diff = base.clone();
    head_diff[0] = 0x99;
    let mut mid_diff = base.clone();
    // Byte 12_000 sits strictly outside head 8 KiB (0..8192) and tail 8 KiB (16384..24576).
    mid_diff[12_000] = 0x77;

    fs::write(dir.path().join("orig.bin"), &base).expect("write orig");
    fs::write(dir.path().join("exact.bin"), &base).expect("write exact");
    fs::write(dir.path().join("head_diff.bin"), &head_diff).expect("write head_diff");
    fs::write(dir.path().join("mid_diff.bin"), &mid_diff).expect("write mid_diff");

    let cancel = AtomicBool::new(false);
    let tree = scan_blocking(dir.path(), &cancel, None).expect("scan");
    let groups = find_duplicate_files(&tree, 1, 10, &cancel);

    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].size_bytes, 24_576);
    let mut rels: Vec<&str> = groups[0]
        .files
        .iter()
        .map(|f| f.relative_path.as_str())
        .collect();
    rels.sort_unstable();
    assert_eq!(rels, vec!["exact.bin", "orig.bin"]);
}

#[test]
fn test_excludes_hardlinks_dataless_and_deleted_nodes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let payload = vec![0x55; 16_384];
    let a = dir.path().join("a.bin");
    let b = dir.path().join("b.bin");
    let c = dir.path().join("c.bin");
    fs::write(&a, &payload).expect("write a");
    fs::write(&b, &payload).expect("write b");
    fs::write(&c, &payload).expect("write c");

    let make_file = |name: &str, phys: u64, dataless: bool| RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::File,
        physical_size: phys,
        logical_size: 16_384,
        modified_epoch: 100,
        permission_denied: false,
        cloud_dataless: dataless,
        children: Vec::new(),
    };
    let root = RawTreeNode {
        name: "root".to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 100,
        permission_denied: false,
        cloud_dataless: false,
        children: vec![
            make_file("a.bin", 16_384, false),
            // Deduplicated hardlink has physical_size == 0 and must be excluded.
            make_file("b.bin", 0, false),
            // Cloud-only dataless stub must be excluded even if physical_size were non-zero.
            make_file("c.bin", 16_384, true),
        ],
    };
    let mut tree = pack_tree(dir.path().to_path_buf(), root, ScanStats::default());
    let cancel = AtomicBool::new(false);
    assert_eq!(find_duplicate_files(&tree, 1, 10, &cancel), Vec::new());

    // Also verify real hardlinks scanned via scan_blocking are excluded on Unix.
    #[cfg(unix)]
    {
        let hl_dir = tempfile::tempdir().expect("tempdir");
        let origin = hl_dir.path().join("origin.bin");
        let linked = hl_dir.path().join("link.bin");
        fs::write(&origin, &payload).expect("write origin");
        fs::hard_link(&origin, &linked).expect("hard_link");
        let scanned = scan_blocking(hl_dir.path(), &cancel, None).expect("scan hardlink");
        assert_eq!(find_duplicate_files(&scanned, 1, 10, &cancel), Vec::new());
    }

    // Verify deleted nodes are excluded.
    let copy_path = dir.path().join("d.bin");
    fs::write(&copy_path, &payload).expect("write d");
    let raw2 = RawTreeNode {
        name: "root".to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 100,
        permission_denied: false,
        cloud_dataless: false,
        children: vec![
            make_file("a.bin", 16_384, false),
            make_file("d.bin", 16_384, false),
        ],
    };
    tree = pack_tree(dir.path().to_path_buf(), raw2, ScanStats::default());
    let d_id = tree.find_rel_path("d.bin").expect("d.bin");
    tree.mark_deleted(d_id);
    assert_eq!(find_duplicate_files(&tree, 1, 10, &cancel), Vec::new());
}

#[test]
fn test_respects_min_bytes_limit_and_cancel() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (prefix, size, byte) in [
        ("small", 1_000, 1u8),
        ("med", 4_000, 2u8),
        ("big", 8_000, 3u8),
    ] {
        let data = vec![byte; size];
        fs::write(dir.path().join(format!("{prefix}_1.bin")), &data).expect("write 1");
        fs::write(dir.path().join(format!("{prefix}_2.bin")), &data).expect("write 2");
    }

    let cancel = AtomicBool::new(false);
    let tree = scan_blocking(dir.path(), &cancel, None).expect("scan");

    let filtered = find_duplicate_files(&tree, 4_000, 10, &cancel);
    assert_eq!(filtered.len(), 2);
    assert_eq!(filtered[0].size_bytes, 8_000);
    assert_eq!(filtered[1].size_bytes, 4_000);

    let limited = find_duplicate_files(&tree, 1, 1, &cancel);
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].size_bytes, 8_000);
    assert_eq!(find_duplicate_files(&tree, 1, 0, &cancel), Vec::new());

    cancel.store(true, Ordering::Relaxed);
    assert_eq!(find_duplicate_files(&tree, 1, 10, &cancel), Vec::new());
}

#[cfg(unix)]
#[test]
fn test_excludes_hardlinks_even_when_both_have_nonzero_physical_size() {
    let dir = tempfile::tempdir().expect("tempdir");
    let payload = vec![0x7E; 16_384];
    let origin = dir.path().join("origin.bin");
    let linked = dir.path().join("linked.bin");
    fs::write(&origin, &payload).expect("write origin");
    fs::hard_link(&origin, &linked).expect("hard_link");

    let file_node = |name: &str| RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::File,
        physical_size: 16_384,
        logical_size: 16_384,
        modified_epoch: 100,
        permission_denied: false,
        cloud_dataless: false,
        children: Vec::new(),
    };
    let make_tree = |children: Vec<RawTreeNode>| {
        pack_tree(
            dir.path().to_path_buf(),
            RawTreeNode {
                name: "root".to_owned(),
                kind: NodeKind::Directory,
                physical_size: 0,
                logical_size: 0,
                modified_epoch: 100,
                permission_denied: false,
                cloud_dataless: false,
                children,
            },
            ScanStats::default(),
        )
    };

    let cancel = AtomicBool::new(false);
    let only_hardlinks = make_tree(vec![file_node("origin.bin"), file_node("linked.bin")]);
    assert_eq!(
        find_duplicate_files(&only_hardlinks, 1, 10, &cancel),
        Vec::new()
    );

    // A separate copy shares content but has a distinct inode, so only 2 entries are reported.
    fs::write(dir.path().join("copy.bin"), &payload).expect("write copy");
    let with_copy = make_tree(vec![
        file_node("origin.bin"),
        file_node("linked.bin"),
        file_node("copy.bin"),
    ]);
    let groups = find_duplicate_files(&with_copy, 1, 10, &cancel);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].files.len(), 2);
    assert_eq!(groups[0].reclaimable_bytes, 16_384);
}
