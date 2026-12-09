use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sektor_platform::FsDirtyDir;

use super::{DirtyPlan, MAX_PATCH_DIRS, PathState, PlannedDir, plan_dirty_dirs_with};

fn dirty(path: &str, recursive: bool) -> FsDirtyDir {
    FsDirtyDir {
        path: PathBuf::from(path),
        recursive,
    }
}

fn always_dir(_: &Path) -> PathState {
    PathState::Dir
}

#[test]
fn test_apfs_data_volume_prefix_and_synthetic_mounts_on_root_scan() {
    let root = Path::new("/");
    let dirs = vec![
        dirty("/System/Volumes/Data/Users/alice/Desktop", false),
        dirty("/System/Volumes/Data", false),
        dirty("/System/Volumes/VM/swapfile0", false),
        dirty("/Volumes/External/backup", true),
        dirty("/dev/ttys001", false),
        dirty("/.vol/1234", false),
        dirty("/.Spotlight-V100/Store-V2", false),
        dirty("/.fseventsd/00001", false),
        dirty("/.DocumentRevisions-V100/db", false),
        dirty("/.TemporaryItems/folders.501", false),
    ];

    let plan = plan_dirty_dirs_with(root, &dirs, &[], &[], always_dir);
    assert_eq!(
        plan,
        DirtyPlan::Patch(vec![PlannedDir {
            abs_path: PathBuf::from("/Users/alice/Desktop"),
            rel_path: "Users/alice/Desktop".to_owned(),
            recursive: false,
        }])
    );
}

#[test]
fn test_data_volume_firmlink_filtering_on_root_scan() {
    let root = Path::new("/");
    let firmlinks = [PathBuf::from("/Users"), PathBuf::from("/Applications")];
    let skipped = vec![
        dirty("/System/Volumes/Data/.Spotlight-V100/Store-V2", false),
        dirty("/System/Volumes/Data/MobileSoftwareUpdate", false),
        dirty("/System/Volumes/Data/MobileSoftwareUpdate/tmp", true),
        dirty("/System/Volumes/Data/", false),
    ];
    assert_eq!(
        plan_dirty_dirs_with(root, &skipped, &[], &firmlinks, always_dir),
        DirtyPlan::UpToDate
    );

    let mapped = vec![dirty("/System/Volumes/Data/Users/alice/", false)];
    assert_eq!(
        plan_dirty_dirs_with(root, &mapped, &[], &firmlinks, always_dir),
        DirtyPlan::Patch(vec![PlannedDir {
            abs_path: PathBuf::from("/Users/alice"),
            rel_path: "Users/alice".to_owned(),
            recursive: false,
        }])
    );
}

#[test]
fn test_ignore_prefixes_filter_self_writes_even_with_apfs_prefix() {
    let root = Path::new("/");
    let ignores = vec![PathBuf::from(
        "/Users/alice/Library/Application Support/Sektor/",
    )];
    let dirs = vec![
        dirty(
            "/System/Volumes/Data/Users/alice/Library/Application Support/Sektor/indexes",
            false,
        ),
        dirty(
            "/Users/alice/Library/Application Support/Sektor/sektor.db",
            false,
        ),
    ];

    let plan = plan_dirty_dirs_with(root, &dirs, &ignores, &[], always_dir);
    assert_eq!(plan, DirtyPlan::UpToDate);
}

#[test]
fn test_deleted_dir_bubbles_to_existing_parent_as_shallow() {
    let root = Path::new("/workspace");
    let existing: HashSet<PathBuf> = [
        PathBuf::from("/workspace"),
        PathBuf::from("/workspace/keep"),
    ]
    .into_iter()
    .collect();
    let files: HashSet<PathBuf> = [PathBuf::from("/workspace/keep/report.txt")]
        .into_iter()
        .collect();

    let dirs = vec![
        dirty("/workspace/deleted_a/deep/nested", true),
        dirty("/workspace/keep/report.txt", false),
    ];

    let plan = plan_dirty_dirs_with(root, &dirs, &[], &[], |p| {
        if existing.contains(p) {
            PathState::Dir
        } else if files.contains(p) {
            PathState::NonDir
        } else {
            PathState::Missing
        }
    });

    assert_eq!(
        plan,
        DirtyPlan::Patch(vec![
            PlannedDir {
                abs_path: PathBuf::from("/workspace"),
                rel_path: String::new(),
                recursive: false,
            },
            PlannedDir {
                abs_path: PathBuf::from("/workspace/keep"),
                rel_path: "keep".to_owned(),
                recursive: false,
            },
        ])
    );
}

#[test]
fn test_recursive_ancestor_coalesces_descendants_but_keeps_sibling_prefix() {
    let root = Path::new("/workspace");
    let dirs = vec![
        dirty("/workspace/src", true),
        dirty("/workspace/src/core", false),
        dirty("/workspace/src/core/deep", true),
        dirty("/workspace/src2/file_dir", false),
    ];

    let plan = plan_dirty_dirs_with(root, &dirs, &[], &[], always_dir);
    assert_eq!(
        plan,
        DirtyPlan::Patch(vec![
            PlannedDir {
                abs_path: PathBuf::from("/workspace/src"),
                rel_path: "src".to_owned(),
                recursive: true,
            },
            PlannedDir {
                abs_path: PathBuf::from("/workspace/src2/file_dir"),
                rel_path: "src2/file_dir".to_owned(),
                recursive: false,
            },
        ])
    );
}

#[test]
fn test_shallow_parent_and_shallow_child_are_both_kept() {
    let root = Path::new("/workspace");
    let dirs = vec![dirty("/workspace/a/b", false), dirty("/workspace/a", false)];

    let plan = plan_dirty_dirs_with(root, &dirs, &[], &[], always_dir);
    assert_eq!(
        plan,
        DirtyPlan::Patch(vec![
            PlannedDir {
                abs_path: PathBuf::from("/workspace/a"),
                rel_path: "a".to_owned(),
                recursive: false,
            },
            PlannedDir {
                abs_path: PathBuf::from("/workspace/a/b"),
                rel_path: "a/b".to_owned(),
                recursive: false,
            },
        ])
    );
}

#[test]
fn test_root_and_ancestor_recursive_trigger_full_rescan() {
    let root = Path::new("/Users/alice");
    for dirs in [
        vec![dirty("/Users/alice", false), dirty("/Users/alice", true)],
        vec![dirty("/", true)],
        vec![dirty("/Users", true)],
        vec![dirty("/System/Volumes/Data", true)],
    ] {
        assert!(matches!(
            plan_dirty_dirs_with(root, &dirs, &[], &[], always_dir),
            DirtyPlan::FullRescan(_)
        ));
    }
    assert_eq!(
        plan_dirty_dirs_with(root, &[dirty("/Users", false)], &[], &[], always_dir),
        DirtyPlan::UpToDate
    );
}

#[test]
fn test_trailing_slash_stripping_normalizes_paths() {
    let root = Path::new("/ws/");
    let dirs = vec![dirty("/ws/sub/", false), dirty("/ws/sub///", false)];
    let DirtyPlan::Patch(planned) = plan_dirty_dirs_with(root, &dirs, &[], &[], always_dir) else {
        panic!("expected Patch plan");
    };
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].abs_path, PathBuf::from("/ws/sub"));
    assert!(!planned[0].abs_path.to_string_lossy().ends_with(['/', '\\']));
    assert_eq!(planned[0].rel_path, "sub");
}

#[test]
fn test_exceeding_max_patch_dirs_triggers_full_rescan() {
    let root = Path::new("/workspace");
    let dirs: Vec<FsDirtyDir> = (0..=MAX_PATCH_DIRS)
        .map(|i| dirty(&format!("/workspace/dir_{i}"), false))
        .collect();

    assert!(matches!(
        plan_dirty_dirs_with(root, &dirs, &[], &[], always_dir),
        DirtyPlan::FullRescan(_)
    ));
}

#[test]
fn test_cloud_storage_skipped_unless_root_is_inside_cloud_storage() {
    let cs = "/Users/alice/Library/CloudStorage/GoogleDrive/Docs";
    let p = |r, rec| plan_dirty_dirs_with(Path::new(r), &[dirty(cs, rec)], &[], &[], always_dir);
    assert_eq!(p("/Users/alice", true), DirtyPlan::UpToDate);
    assert_eq!(
        p("/Users/alice/Library/CloudStorage", false),
        DirtyPlan::Patch(vec![PlannedDir {
            abs_path: PathBuf::from(cs),
            rel_path: "GoogleDrive/Docs".to_owned(),
            recursive: false,
        }])
    );
}
