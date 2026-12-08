//! Unit tests for permanent deletion safety guards and terminal path resolution.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use sektor_core::CoreError;

use crate::actions::resolve_terminal_dir;
use crate::delete::{delete_permanently, validate_deletable_path};

#[test]
fn validate_deletable_path_rejects_roots_system_dirs_traversals_and_home() {
    assert!(matches!(
        validate_deletable_path(Path::new("")),
        Err(CoreError::Validation(_))
    ));

    #[cfg(not(windows))]
    for forbidden in [
        "/",
        "/System",
        "/Applications",
        "/Users",
        "/Library",
        "/usr",
        "/bin",
        "/sbin",
        "/etc",
        "/var",
        "/private",
        "/Volumes",
        "/dev",
        "/Users/alice/..",
        "/System/.",
    ] {
        assert!(
            matches!(
                validate_deletable_path(Path::new(forbidden)),
                Err(CoreError::Validation(_))
            ),
            "expected {forbidden} to be rejected"
        );
    }

    #[cfg(target_os = "macos")]
    for case_variant in ["/system", "/USERS", "/library"] {
        assert!(
            matches!(
                validate_deletable_path(Path::new(case_variant)),
                Err(CoreError::Validation(_))
            ),
            "expected case variant {case_variant} to be rejected on macOS"
        );
    }

    #[cfg(windows)]
    for forbidden in [r"C:\", r"C:\Windows", r"C:\Users", r"C:\Users\alice\.."] {
        assert!(
            matches!(
                validate_deletable_path(Path::new(forbidden)),
                Err(CoreError::Validation(_))
            ),
            "expected {forbidden} to be rejected on Windows"
        );
    }

    if let Some(home) = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")) {
        let home_path = PathBuf::from(&home);
        assert!(matches!(
            validate_deletable_path(&home_path),
            Err(CoreError::Validation(_))
        ));
        let via_parent = home_path.join("child_placeholder").join("..");
        assert!(matches!(
            validate_deletable_path(&via_parent),
            Err(CoreError::Validation(_))
        ));
    }
}

#[test]
fn delete_permanently_removes_temp_files_dirs_and_symlinks() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let file = dir.path().join("obsolete.bin");
    fs::write(&file, b"payload").expect("write temp file");
    assert!(validate_deletable_path(&file).is_ok());
    delete_permanently(&file).expect("delete temp file");
    assert!(!file.exists());

    let nested = dir.path().join("folder");
    fs::create_dir(&nested).expect("create nested dir");
    fs::write(nested.join("inner.txt"), b"hello").expect("write inner file");
    delete_permanently(&nested).expect("delete temp dir");
    assert!(!nested.exists());

    let missing = dir.path().join("missing.bin");
    assert!(matches!(
        delete_permanently(&missing),
        Err(CoreError::NotFound(_))
    ));

    #[cfg(unix)]
    {
        let target = dir.path().join("keep_me");
        fs::create_dir(&target).expect("create target dir");
        fs::write(target.join("precious.txt"), b"stay").expect("write target file");

        let link = dir.path().join("dir_link");
        std::os::unix::fs::symlink(&target, &link).expect("create symlink");
        delete_permanently(&link).expect("delete symlink only");
        assert!(fs::symlink_metadata(&link).is_err());
        assert!(target.exists(), "symlink target must remain intact");

        // Trailing slash on a directory symlink must still unlink the symlink, never wipe its target.
        let slash_link = dir.path().join("dir_link_slash");
        std::os::unix::fs::symlink(&target, &slash_link).expect("create slash symlink");
        let with_slash = PathBuf::from(format!("{}/", slash_link.display()));
        delete_permanently(&with_slash).expect("delete trailing-slash symlink only");
        assert!(fs::symlink_metadata(&slash_link).is_err());
        assert!(
            target.join("precious.txt").exists(),
            "trailing-slash symlink target must remain intact"
        );
    }
}

#[test]
fn resolve_terminal_dir_maps_file_to_parent_and_rejects_missing() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let file = dir.path().join("notes.txt");
    fs::write(&file, b"ok").expect("write temp file");

    assert_eq!(resolve_terminal_dir(dir.path()).expect("dir"), dir.path());
    assert_eq!(
        resolve_terminal_dir(&file).expect("file parent"),
        dir.path()
    );

    let missing = dir.path().join("missing");
    assert!(matches!(
        resolve_terminal_dir(&missing),
        Err(CoreError::NotFound(_))
    ));

    // A bare relative filename in the current working directory must resolve to ".".
    assert!(
        Path::new("Cargo.toml").is_file(),
        "expected Cargo.toml in crate working directory"
    );
    assert_eq!(
        resolve_terminal_dir(Path::new("Cargo.toml")).expect("bare relative file"),
        Path::new(".")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn delete_permanently_rejects_mount_point_boundary() {
    use std::os::unix::fs::MetadataExt;

    let mount = Path::new("/System/Volumes/VM");
    let parent = Path::new("/System/Volumes");
    if let (Ok(m), Ok(p)) = (fs::symlink_metadata(mount), fs::symlink_metadata(parent))
        && m.file_type().is_dir()
        && m.dev() != p.dev()
    {
        let err = delete_permanently(mount).expect_err("mount point must be rejected");
        assert!(
            matches!(err, CoreError::Validation(ref msg) if msg.contains("mount point")),
            "unexpected error: {err}"
        );
    }
}
