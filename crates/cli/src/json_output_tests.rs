use std::path::Path;

use sektor_core::{FullDiskAccessStatus, SizeUnit};

use crate::commands::ScanSyncMode;
use crate::output::{write_bloat, write_diff, write_scan, write_volumes};
use crate::output_tests::{sample_diff, sample_findings, sample_tree, sample_volumes};

#[test]
fn test_volumes_json_output() {
    let (volumes, snapshots) = sample_volumes();
    let mut buf = Vec::new();
    write_volumes(
        &mut buf,
        &volumes,
        FullDiskAccessStatus::Limited,
        &snapshots,
        SizeUnit::Decimal,
        true,
    )
    .expect("write volumes json");

    let parsed: serde_json::Value = serde_json::from_slice(&buf).expect("valid json");
    assert_eq!(parsed["full_disk_access"], "Limited");
    assert_eq!(parsed["apfs_snapshot_count"], 1);
    assert_eq!(parsed["volumes"][0]["name"], "Macintosh HD");
    assert_eq!(parsed["volumes"][0]["used_bytes"], 300_000_000_000_u64);
}

#[test]
fn test_scan_json_output() {
    let tree = sample_tree();
    let mut buf = Vec::new();
    write_scan(
        &mut buf,
        &tree,
        10,
        Some(7),
        ScanSyncMode::Full,
        SizeUnit::Decimal,
        true,
    )
    .expect("write scan json");

    let parsed: serde_json::Value = serde_json::from_slice(&buf).expect("valid json");
    assert_eq!(parsed["root_path"], "/Users/dev/project");
    assert_eq!(parsed["saved_scan_id"], 7);
    assert_eq!(parsed["sync_mode"], "full");
    assert_eq!(parsed["stats"]["duration_ms"], 42);
    assert_eq!(parsed["top_children"][0]["name"], "target");
    assert_eq!(parsed["top_children"][1]["name"], "clip.mp4");
}

#[test]
fn test_scan_json_output_sync_modes() {
    let tree = sample_tree();
    let cases = [
        (ScanSyncMode::CachedFresh, "cached_fresh"),
        (
            ScanSyncMode::IncrementalPatched {
                dirs: 3,
                duration_ms: 12,
            },
            "incremental_patched",
        ),
        (ScanSyncMode::CachedOnly, "cached_only"),
    ];
    for (mode, expected) in cases {
        let mut buf = Vec::new();
        write_scan(&mut buf, &tree, 5, None, mode, SizeUnit::Decimal, true)
            .expect("write scan json");
        let parsed: serde_json::Value = serde_json::from_slice(&buf).expect("valid json");
        assert_eq!(parsed["sync_mode"], expected);
        assert_eq!(parsed["root_path"], "/Users/dev/project");
        assert!(parsed["saved_scan_id"].is_null());
    }
}

#[test]
fn test_bloat_json_output_preserves_full_summary_when_truncated() {
    let findings = sample_findings();
    let mut buf = Vec::new();
    write_bloat(
        &mut buf,
        Path::new("/work"),
        &findings,
        2,
        SizeUnit::Decimal,
        true,
    )
    .expect("write bloat json");

    let parsed: serde_json::Value = serde_json::from_slice(&buf).expect("valid json");
    assert_eq!(parsed["root_path"], "/work");
    assert_eq!(parsed["total_reclaimable_bytes"], 2_600_000);
    assert_eq!(parsed["total_findings"], 3);
    assert_eq!(parsed["by_safety"]["safe_bytes"], 2_000_000);
    assert_eq!(parsed["by_safety"]["caution_bytes"], 500_000);
    assert_eq!(parsed["by_safety"]["review_bytes"], 100_000);
    assert_eq!(parsed["findings"].as_array().map(Vec::len), Some(2));
}

#[test]
fn test_diff_json_output_missing_and_present() {
    let mut missing = Vec::new();
    write_diff(&mut missing, "/work", None, 25, SizeUnit::Decimal, true)
        .expect("write missing diff json");
    let missing_json: serde_json::Value = serde_json::from_slice(&missing).expect("valid json");
    assert_eq!(missing_json["has_diff"], false);
    assert_eq!(missing_json["deltas"].as_array().map(Vec::len), Some(0));

    let diff = sample_diff();
    let mut present = Vec::new();
    write_diff(
        &mut present,
        "/work",
        Some(&diff),
        1,
        SizeUnit::Decimal,
        true,
    )
    .expect("write present diff json");
    let present_json: serde_json::Value = serde_json::from_slice(&present).expect("valid json");
    assert_eq!(present_json["has_diff"], true);
    assert_eq!(present_json["total_delta_bytes"], 500_000);
    assert_eq!(present_json["deltas"].as_array().map(Vec::len), Some(1));
    assert_eq!(present_json["deltas"][0]["rel_path"], "target");
}
