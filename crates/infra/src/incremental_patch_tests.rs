use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use sektor_platform::FsDirtyDir;

use crate::incremental::{DirtyPreview, IncrementalResult, apply_dirty_dirs, preview_dirty_dirs};
use crate::scanner::scan_blocking;

fn write_sized(path: &Path, byte: u8, len: usize) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parents");
    }
    fs::write(path, vec![byte; len]).expect("write file");
}

fn dirty_dir(base: &Path, rel: &str, recursive: bool) -> FsDirtyDir {
    FsDirtyDir {
        path: base.join(rel),
        recursive,
    }
}

#[cfg(unix)]
#[test]
fn test_patch_shallow_preserves_cross_dir_hardlink_dedup() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();

    let src_file = root.join("dir_a/shared.bin");
    let dst_file = root.join("dir_b/shared.bin");
    write_sized(&src_file, b'H', 32_768);
    fs::create_dir_all(root.join("dir_b")).expect("create dir_b");
    fs::hard_link(&src_file, &dst_file).expect("create cross-dir hardlink");

    let cancel = AtomicBool::new(false);
    let initial = scan_blocking(root, &cancel, None).expect("initial scan");
    let a_phys = initial
        .node(initial.find_rel_path("dir_a/shared.bin").expect("dir_a"))
        .expect("node a")
        .physical_size;
    let b_phys = initial
        .node(initial.find_rel_path("dir_b/shared.bin").expect("dir_b"))
        .expect("node b")
        .physical_size;
    assert!(
        (a_phys == 0) ^ (b_phys == 0),
        "exactly one hardlink copy should be deduplicated to 0 physical bytes (a={a_phys}, b={b_phys})"
    );
    let (primary_dir, dedup_dir) = if a_phys == 0 {
        ("dir_b", "dir_a")
    } else {
        ("dir_a", "dir_b")
    };

    // Edit a sibling inside the directory holding the deduplicated hardlink copy.
    write_sized(&root.join(dedup_dir).join("sibling.bin"), b'S', 4_096);
    let dirty = [dirty_dir(&initial.root_path, dedup_dir, false)];
    let IncrementalResult::Patched { tree: patched, .. } =
        apply_dirty_dirs(&initial, &dirty, &[]).expect("patch dedup dir")
    else {
        panic!("expected Patched result");
    };

    let dedup_rel = format!("{dedup_dir}/shared.bin");
    let dedup_after = patched
        .node(patched.find_rel_path(&dedup_rel).expect("dedup node"))
        .expect("dedup after")
        .physical_size;
    assert_eq!(
        dedup_after, 0,
        "deduped hardlink must not be double-counted"
    );

    let full_after_sibling = scan_blocking(root, &cancel, None).expect("full scan after sibling");
    assert_eq!(
        patched.stats.total_physical_bytes,
        full_after_sibling.stats.total_physical_bytes
    );

    // Unlinking the primary copy drops link_count to 1, so the remaining copy regains its size.
    fs::remove_file(root.join(primary_dir).join("shared.bin")).expect("remove primary hardlink");
    let dirty_both = [
        dirty_dir(&patched.root_path, primary_dir, false),
        dirty_dir(&patched.root_path, dedup_dir, false),
    ];
    let IncrementalResult::Patched {
        tree: after_unlink, ..
    } = apply_dirty_dirs(&patched, &dirty_both, &[]).expect("patch after unlink")
    else {
        panic!("expected Patched after unlink");
    };

    let full_after_unlink = scan_blocking(root, &cancel, None).expect("full scan after unlink");
    assert_eq!(
        after_unlink.stats.total_physical_bytes,
        full_after_unlink.stats.total_physical_bytes
    );
    let remaining_phys = after_unlink
        .node(after_unlink.find_rel_path(&dedup_rel).expect("remaining"))
        .expect("remaining node")
        .physical_size;
    assert!(remaining_phys > 0);
}

#[test]
fn test_patch_shallow_preserves_same_dir_hardlink_pair() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();

    let first = root.join("same/link_a.bin");
    let second = root.join("same/link_b.bin");
    write_sized(&first, b'P', 32_768);
    fs::hard_link(&first, &second).expect("same-dir hardlink");

    let cancel = AtomicBool::new(false);
    let initial = scan_blocking(root, &cancel, None).expect("initial scan");
    write_sized(&root.join("same/extra.bin"), b'E', 4_096);

    let dirty = [dirty_dir(&initial.root_path, "same", false)];
    let IncrementalResult::Patched { tree: patched, .. } =
        apply_dirty_dirs(&initial, &dirty, &[]).expect("patch same dir")
    else {
        panic!("expected Patched");
    };

    let full = scan_blocking(root, &cancel, None).expect("full scan");
    assert_eq!(
        patched.stats.total_physical_bytes,
        full.stats.total_physical_bytes
    );
}

#[test]
fn test_incremental_patch_handles_file_replaced_by_directory() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    write_sized(&root.join("swap"), b'f', 4_096);

    let cancel = AtomicBool::new(false);
    let initial = scan_blocking(root, &cancel, None).expect("initial scan");
    fs::remove_file(root.join("swap")).expect("remove file");
    write_sized(&root.join("swap/inside.bin"), b'g', 16_384);

    let dirty = [dirty_dir(&initial.root_path, "swap", false)];
    let IncrementalResult::Patched { tree, .. } =
        apply_dirty_dirs(&initial, &dirty, &[]).expect("apply dirty")
    else {
        panic!("expected Patched");
    };
    let full = scan_blocking(root, &cancel, None).expect("full scan");
    assert_eq!(
        tree.stats.total_physical_bytes,
        full.stats.total_physical_bytes
    );
    assert_eq!(tree.stats.file_count, full.stats.file_count);
    assert!(tree.find_rel_path("swap/inside.bin").is_some());
}

#[test]
fn test_preview_dirty_dirs_classifies_batches() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = fs::canonicalize(tmp.path()).expect("canonical root");
    fs::create_dir(root.join("sub")).expect("create sub");

    assert_eq!(preview_dirty_dirs(&root, &[], &[]), DirtyPreview::UpToDate);
    assert_eq!(
        preview_dirty_dirs(&root, &[dirty_dir(&root, "sub", false)], &[]),
        DirtyPreview::PatchDirs(1)
    );
    assert_eq!(
        preview_dirty_dirs(
            &root,
            &[FsDirtyDir {
                path: root.parent().expect("parent").to_path_buf(),
                recursive: true,
            }],
            &[],
        ),
        DirtyPreview::FullRescan
    );
}
