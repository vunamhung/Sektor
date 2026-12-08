use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use sektor_core::{CoreError, ScanStats, ScanTree, VolumeInfo};

use super::{ScanEvent, apply_volume_info, scan_blocking, start_scan};
use crate::runtime::AsyncRuntime;

#[test]
fn test_scan_blocking_validates_target_and_cancel() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("does-not-exist");
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        scan_blocking(&missing, &cancel, None),
        Err(CoreError::NotFound(_))
    ));

    let file_path = dir.path().join("plain.txt");
    fs::write(&file_path, b"hello").expect("write file");
    assert!(matches!(
        scan_blocking(&file_path, &cancel, None),
        Err(CoreError::Validation(_))
    ));

    cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        scan_blocking(dir.path(), &cancel, None).expect_err("canceled"),
        CoreError::Canceled
    );
}

#[test]
fn test_scan_blocking_dedups_hardlinks_and_skips_symlink_cycles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sub = dir.path().join("nested");
    fs::create_dir(&sub).expect("create subdir");

    let payload = vec![b'a'; 16_384];
    let original = sub.join("origin.bin");
    let linked = dir.path().join("hardlink.bin");
    fs::write(&original, &payload).expect("write payload");
    fs::hard_link(&original, &linked).expect("create hard link");

    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path(), sub.join("loop_link")).expect("create symlink");
    #[cfg(unix)]
    let symlink_logical = u64::try_from(dir.path().as_os_str().len()).unwrap_or(0);
    #[cfg(not(unix))]
    let symlink_logical = 0u64;

    let cancel = AtomicBool::new(false);
    let (tx, rx) = async_channel::bounded(16);
    let tree = scan_blocking(dir.path(), &cancel, Some(&tx)).expect("scan tempdir");
    drop(tx);

    let mut progress_count = 0usize;
    let mut last_ratio = 0.0f32;
    while let Ok(ev) = rx.try_recv() {
        if let ScanEvent::Progress { progress_ratio, .. } = ev {
            assert!((0.0..=1.0).contains(&progress_ratio));
            assert!(progress_ratio >= last_ratio);
            last_ratio = progress_ratio;
            progress_count += 1;
        }
    }
    assert!(progress_count >= 1);
    assert_eq!(tree.stats.file_count, 2);
    assert_eq!(tree.stats.dir_count, 2);
    assert_eq!(tree.stats.total_logical_bytes, 32_768 + symlink_logical);
    assert!(tree.stats.total_physical_bytes > 0);
    #[cfg(unix)]
    {
        assert_eq!(tree.stats.hardlink_deduped_count, 1);
        assert!(tree.stats.hardlink_saved_bytes > 0);
        assert!(tree.stats.total_physical_bytes >= 16_384);
        assert_eq!(
            tree.stats.total_physical_bytes,
            tree.stats.hardlink_saved_bytes
        );
    }
    #[cfg(not(unix))]
    {
        assert_eq!(tree.stats.hardlink_deduped_count, 0);
        assert_eq!(tree.stats.hardlink_saved_bytes, 0);
        assert_eq!(tree.stats.total_physical_bytes, 32_768);
    }
}

#[cfg(unix)]
#[test]
fn test_scan_blocking_records_permission_denied_subdirs() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let locked = dir.path().join("locked");
    fs::create_dir(&locked).expect("create locked dir");
    fs::write(locked.join("secret.txt"), b"hidden").expect("write secret");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod 000");

    let is_actually_blocked = fs::read_dir(&locked).is_err();
    let cancel = AtomicBool::new(false);
    let result = scan_blocking(dir.path(), &cancel, None);

    // Restore permissions before asserting so tempdir cleanup always succeeds.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).expect("restore chmod");

    let tree = result.expect("scan should succeed despite locked subdir");
    if is_actually_blocked {
        assert_eq!(tree.stats.permission_denied_count, 1);
        let locked_id = tree
            .child_ids(tree.root_id())
            .find(|&id| tree.name(id) == "locked")
            .expect("locked node should exist");
        assert!(tree.node(locked_id).is_some_and(|n| n.permission_denied));
    }
}

#[test]
fn test_start_scan_emits_completed_event_and_handle_cancel() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("sample.txt"), b"sektor").expect("write file");

    let rt = AsyncRuntime::new().expect("build runtime");
    let handle = start_scan(dir.path().to_path_buf(), &rt);

    let mut completed = None;
    while let Ok(event) = handle.rx.recv_blocking() {
        match event {
            ScanEvent::Progress { .. } => {}
            ScanEvent::Completed { tree, .. } => {
                completed = Some(tree);
                break;
            }
            ScanEvent::Failed(err) => panic!("unexpected scan failure: {err}"),
        }
    }

    let tree = completed.expect("should emit Completed event");
    assert_eq!(tree.stats.file_count, 1);
    assert_eq!(tree.stats.total_logical_bytes, 6);
    handle.cancel();
}

#[test]
fn test_walk_progress_ratio_reaches_full_completion_across_nested_dirs() {
    use crate::scanner_context::WalkContext;
    use crate::scanner_walker::walk_root;

    let dir = tempfile::tempdir().expect("tempdir");
    for branch in ["a", "b", "c"] {
        let bdir = dir.path().join(branch);
        fs::create_dir(&bdir).expect("create branch");
        fs::create_dir(bdir.join("leaf1")).expect("create leaf1");
        fs::create_dir(bdir.join("leaf2")).expect("create leaf2");
        fs::write(bdir.join("leaf1/data.bin"), b"12345").expect("write file");
    }
    fs::create_dir(dir.path().join("empty")).expect("create empty");

    let cancel = AtomicBool::new(false);
    let ctx = WalkContext::new(dir.path(), &cancel, None);
    let _ = walk_root(&ctx, dir.path(), 0).expect("walk_root");
    assert!((ctx.progress_ratio() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn test_apply_volume_info_handles_purgeable_hidden_and_clone_overlap() {
    let vol = VolumeInfo {
        name: "Macintosh HD".to_owned(),
        mount_point: PathBuf::from("/"),
        fs_type: "apfs".to_owned(),
        total_bytes: 500_000,
        available_bytes: 200_000,
        used_bytes: 300_000,
        purgeable_bytes: Some(25_000),
        is_internal: true,
        is_read_only: false,
    };

    // Subdirectory scan: propagates purgeable_bytes without setting hidden/clone overlap.
    let mut sub_tree = ScanTree {
        root_path: PathBuf::from("/Users/alice"),
        nodes: Vec::new(),
        names: String::new(),
        stats: ScanStats {
            total_physical_bytes: 100_000,
            ..ScanStats::default()
        },
    };
    apply_volume_info(&mut sub_tree, &vol);
    assert_eq!(sub_tree.stats.purgeable_bytes, Some(25_000));
    assert_eq!(sub_tree.stats.hidden_space_bytes, None);
    assert_eq!(sub_tree.stats.clone_overlap_bytes, None);

    // Volume-root scan with hidden space (scanned < used).
    let mut root_tree = ScanTree {
        root_path: PathBuf::from("/"),
        nodes: Vec::new(),
        names: String::new(),
        stats: ScanStats {
            total_physical_bytes: 260_000,
            clone_overlap_bytes: Some(9_999),
            ..ScanStats::default()
        },
    };
    apply_volume_info(&mut root_tree, &vol);
    assert_eq!(root_tree.stats.purgeable_bytes, Some(25_000));
    assert_eq!(root_tree.stats.hidden_space_bytes, Some(40_000));
    assert_eq!(root_tree.stats.clone_overlap_bytes, None);

    // Volume-root scan with APFS clone overlap (scanned > used).
    root_tree.stats.total_physical_bytes = 350_000;
    apply_volume_info(&mut root_tree, &vol);
    assert_eq!(root_tree.stats.clone_overlap_bytes, Some(50_000));
    assert_eq!(root_tree.stats.hidden_space_bytes, Some(0));
}
