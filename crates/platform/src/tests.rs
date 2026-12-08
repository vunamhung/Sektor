use std::collections::HashMap;
use std::fs;
#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use sektor_core::FullDiskAccessStatus;
use sektor_core::{CoreError, NodeKind};

use crate::{DirEntryMeta, fallback, is_permission_error, read_dir_entries, stat_dev};
#[cfg(target_os = "macos")]
use crate::{
    check_full_disk_access, list_apfs_snapshots, list_volumes, macos_data_volume_dev,
    macos_firmlinks, volume_for_path,
};

#[test]
fn read_dir_entries_handles_files_dirs_symlinks_and_hardlinks() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let root = dir.path();

    let payload = vec![b'A'; 4096];
    let file_path = root.join("alpha.bin");
    fs::write(&file_path, &payload).expect("write alpha.bin");

    let subdir_path = root.join("nested_dir");
    fs::create_dir(&subdir_path).expect("create nested_dir");
    fs::write(subdir_path.join("child.txt"), b"hello").expect("write nested child");

    let hardlink_src = root.join("hl_one.txt");
    let hardlink_dst = root.join("hl_two.txt");
    fs::write(&hardlink_src, b"shared hardlink payload").expect("write hl_one.txt");
    fs::hard_link(&hardlink_src, &hardlink_dst).expect("create hard link");

    #[cfg(unix)]
    std::os::unix::fs::symlink(&file_path, root.join("link_to_alpha")).expect("create symlink");

    let root_dev = stat_dev(root).expect("stat_dev tempdir");
    let entries = read_dir_entries(root).expect("read_dir_entries");
    assert!(entries.iter().all(|e| e.name != "." && e.name != ".."));

    let by_name: HashMap<&str, &DirEntryMeta> =
        entries.iter().map(|e| (e.name.as_str(), e)).collect();

    let alpha = by_name.get("alpha.bin").expect("alpha.bin present");
    assert_eq!(alpha.kind, NodeKind::File);
    assert_eq!(alpha.logical_size, 4096);
    assert!(alpha.physical_size > 0);
    assert!(alpha.modified_epoch > 0);
    assert_eq!(alpha.dev, root_dev);
    #[cfg(unix)]
    assert!(alpha.inode > 0);
    assert_eq!(alpha.link_count, 1);

    let nested = by_name.get("nested_dir").expect("nested_dir present");
    assert_eq!(nested.kind, NodeKind::Directory);
    assert_eq!(nested.logical_size, 0);
    assert_eq!(nested.physical_size, 0);
    assert_eq!(nested.dev, root_dev);

    #[cfg(unix)]
    {
        let link = by_name.get("link_to_alpha").expect("symlink present");
        assert_eq!(link.kind, NodeKind::Symlink);
    }

    let hl1 = by_name.get("hl_one.txt").expect("hl_one.txt present");
    let hl2 = by_name.get("hl_two.txt").expect("hl_two.txt present");
    assert_eq!(hl1.kind, NodeKind::File);
    assert_eq!(hl2.kind, NodeKind::File);
    #[cfg(unix)]
    {
        assert!(hl1.link_count >= 2);
        assert_eq!(hl1.link_count, hl2.link_count);
        assert_eq!(hl1.inode, hl2.inode);
        assert_eq!(hl1.dev, hl2.dev);
    }

    // Cross-check primary implementation against fallback implementation.
    let fb_entries = fallback::read_dir_entries(root).expect("fallback read_dir_entries");
    let fb_by_name: HashMap<&str, &DirEntryMeta> =
        fb_entries.iter().map(|e| (e.name.as_str(), e)).collect();
    assert_eq!(by_name.len(), fb_by_name.len());
    for (name, primary) in &by_name {
        let fb = fb_by_name.get(name).expect("entry present in fallback");
        assert_eq!(primary.kind, fb.kind);
        assert_eq!(primary.logical_size, fb.logical_size);
        assert_eq!(primary.physical_size, fb.physical_size);
        assert_eq!(primary.modified_epoch, fb.modified_epoch);
        assert_eq!(primary.inode, fb.inode);
        assert_eq!(primary.dev, fb.dev);
        assert_eq!(primary.link_count, fb.link_count);
        assert_eq!(primary.cloud_dataless, fb.cloud_dataless);
    }
}

#[test]
fn read_dir_entries_missing_path_returns_not_found() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let missing = dir.path().join("does_not_exist");
    let err = read_dir_entries(&missing).expect_err("missing dir must fail");
    assert!(matches!(err, CoreError::NotFound(_)));
    assert!(!is_permission_error(&err));
}

#[test]
fn permission_error_classification() {
    let perm = CoreError::Platform("permission denied: /private/var/root".to_owned());
    assert!(is_permission_error(&perm));

    let upper = CoreError::Platform("Permission Denied (os error 13)".to_owned());
    assert!(is_permission_error(&upper));

    let other = CoreError::Platform("not a directory".to_owned());
    assert!(!is_permission_error(&other));
    assert!(!is_permission_error(&CoreError::Canceled));
}

#[cfg(unix)]
#[test]
fn read_dir_entries_permission_denied_detected() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("create tempdir");
    let locked = dir.path().join("locked_dir");
    fs::create_dir(&locked).expect("create locked_dir");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod 000");

    let primary_res = read_dir_entries(&locked);
    let fallback_res = fallback::read_dir_entries(&locked);

    // Always restore permissions so tempfile cleanup succeeds.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("restore chmod 755");

    // Root ignores mode 000; only assert permission denial for non-root test runs.
    if let Err(err) = primary_res {
        assert!(is_permission_error(&err), "unexpected error: {err}");
    }
    if let Err(err) = fallback_res {
        assert!(is_permission_error(&err), "unexpected error: {err}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_volumes_and_lookup() {
    let volumes = list_volumes();
    assert!(!volumes.is_empty(), "expected at least root volume");

    let root = volumes
        .iter()
        .find(|v| v.mount_point == Path::new("/"))
        .expect("root volume '/' present");
    assert_eq!(root.name, "Macintosh HD");
    assert!(root.total_bytes > 0);
    assert!(root.used_bytes <= root.total_bytes);
    let purgeable = root
        .purgeable_bytes
        .expect("root purgeable_bytes populated");
    assert!(purgeable <= root.total_bytes);

    for vol in &volumes {
        let mount = vol.mount_point.to_string_lossy();
        assert_ne!(mount, "/dev");
        assert!(!mount.starts_with("/System/Volumes/"));
        assert!(!matches!(
            vol.fs_type.as_str(),
            "devfs" | "autofs" | "nullfs" | "synthfs"
        ));
    }

    let dir = tempfile::tempdir().expect("create tempdir");
    let resolved = volume_for_path(dir.path()).expect("volume_for_path tempdir");
    assert_eq!(resolved.mount_point, Path::new("/"));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_firmlinks_and_data_dev_and_fda() {
    let firmlinks = macos_firmlinks();
    assert!(
        !firmlinks.is_empty(),
        "expected /usr/share/firmlinks entries"
    );
    assert!(firmlinks.contains(&PathBuf::from("/Users")));
    assert!(firmlinks.contains(&PathBuf::from("/Applications")));
    for link in &firmlinks {
        let text = link.to_string_lossy();
        assert!(text.starts_with('/'));
        assert!(!text.starts_with("//"));
    }

    let parsed = crate::macos::apfs::parse_firmlinks(
        "# comment\n\nUsers\tUsers\n/Applications\tApplications\n",
    );
    assert_eq!(
        parsed,
        vec![PathBuf::from("/Users"), PathBuf::from("/Applications")]
    );

    let data_dev = macos_data_volume_dev().expect("Data volume dev present");
    assert!(data_dev > 0);

    let fda = check_full_disk_access();
    assert!(matches!(
        fda,
        FullDiskAccessStatus::Granted | FullDiskAccessStatus::Limited
    ));

    // Must never panic on valid or invalid volume paths.
    let _ = list_apfs_snapshots(Path::new("/"));
    let _ = list_apfs_snapshots(Path::new("/System/Volumes/Data"));
    assert_eq!(
        list_apfs_snapshots(Path::new("/nonexistent-sektor-volume")),
        Vec::new()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn attr_parser_handles_malformed_records_safely() {
    use crate::macos::attr_parse::for_each_record;
    use crate::macos::scanner::parse_dir_record;

    // Zero-length record must terminate immediately without looping.
    let mut visited = 0usize;
    for_each_record(&[0u8; 32], 10, |_| visited += 1);
    assert_eq!(visited, 0);

    // Truncated record where declared length exceeds buffer.
    let mut truncated = vec![0u8; 16];
    truncated[0..4].copy_from_slice(&1024u32.to_ne_bytes());
    for_each_record(&truncated, 1, |_| visited += 1);
    assert_eq!(visited, 0);

    // Record with negative attr_dataoffset must return None cleanly.
    let mut bad_ref = vec![0u8; 36];
    bad_ref[0..4].copy_from_slice(&36u32.to_ne_bytes());
    bad_ref[4..8].copy_from_slice(&libc::ATTR_CMN_NAME.to_ne_bytes());
    bad_ref[24..28].copy_from_slice(&(-8i32).to_ne_bytes());
    bad_ref[28..32].copy_from_slice(&4u32.to_ne_bytes());
    for_each_record(&bad_ref, 1, |cursor| {
        assert!(parse_dir_record(cursor, 1).is_none());
    });
}
