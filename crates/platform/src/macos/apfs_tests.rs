//! Unit tests for macOS APFS snapshot merging and snapshot date validation.

use std::path::PathBuf;

use sektor_core::{ApfsSnapshotInfo, CoreError};

use crate::macos::apfs::{
    DATA_VOLUME_PATH, TIME_MACHINE_PREFIX, delete_apfs_snapshot, extract_snapshot_date,
    merge_snapshots,
};

#[test]
fn merge_snapshots_deduplicates_by_name_and_preserves_tm_flag() {
    let tm_name = "com.apple.TimeMachine.2026-01-01-000000.local".to_owned();
    let data_snaps = vec![ApfsSnapshotInfo {
        name: tm_name.clone(),
        volume_path: PathBuf::from(DATA_VOLUME_PATH),
        is_time_machine: tm_name.starts_with(TIME_MACHINE_PREFIX),
    }];
    let root_snaps = vec![
        ApfsSnapshotInfo {
            name: tm_name.clone(),
            volume_path: PathBuf::from("/"),
            is_time_machine: tm_name.starts_with(TIME_MACHINE_PREFIX),
        },
        ApfsSnapshotInfo {
            name: "com.apple.os.update-abc".to_owned(),
            volume_path: PathBuf::from("/"),
            is_time_machine: false,
        },
    ];

    let merged = merge_snapshots(data_snaps, root_snaps);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].name, tm_name);
    assert_eq!(merged[0].volume_path, PathBuf::from(DATA_VOLUME_PATH));
    assert!(merged[0].is_time_machine);
    assert_eq!(merged[1].name, "com.apple.os.update-abc");
    assert!(!merged[1].is_time_machine);
}

#[test]
fn extract_snapshot_date_accepts_raw_and_time_machine_names() {
    assert_eq!(
        extract_snapshot_date("2026-12-08-143022").expect("raw date valid"),
        "2026-12-08-143022"
    );
    assert_eq!(
        extract_snapshot_date("com.apple.TimeMachine.2026-12-08-143022.local")
            .expect("full TM snapshot name valid"),
        "2026-12-08-143022"
    );
}

#[test]
fn extract_snapshot_date_rejects_malformed_and_injection_inputs() {
    for bad in [
        "",
        "/",
        "--help",
        "-2026-12-08-14302",
        "2026-12-08-14302",
        "2026-12-08-1430220",
        "2026-12-08_143022",
        "2026-12-08-143022; rm -rf /",
        "2026-12-08-14302a",
        "com.apple.os.update-1234567890",
        "com.apple.TimeMachine.2026-12-08-143022.backup",
        "com.apple.TimeMachine.2026-12-08-143022",
        "2026-12-08-143022.local",
        " 2026-12-08-143022",
    ] {
        assert!(
            matches!(extract_snapshot_date(bad), Err(CoreError::Validation(_))),
            "expected '{bad}' to be rejected"
        );
        assert!(
            matches!(delete_apfs_snapshot(bad), Err(CoreError::Validation(_))),
            "delete_apfs_snapshot must reject '{bad}' before spawning tmutil"
        );
    }
}
