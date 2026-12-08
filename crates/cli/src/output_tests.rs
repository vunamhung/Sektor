use std::path::{Path, PathBuf};

use sektor_core::{
    ApfsSnapshotInfo, BloatCategory, BloatFinding, BloatSafety, DirDelta, FullDiskAccessStatus,
    NodeId, NodeKind, RawTreeNode, ScanRecord, ScanStats, ScanTree, SizeUnit, VolumeInfo,
    pack_tree,
};

use crate::commands::ScanSyncMode;
use crate::output::{write_bloat, write_diff, write_scan, write_volumes};
use crate::table::summarize_bloat_safety;

fn raw_node(name: &str, kind: NodeKind, size: u64, children: Vec<RawTreeNode>) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind,
        physical_size: size,
        logical_size: size,
        modified_epoch: 1_700_000_000,
        permission_denied: false,
        cloud_dataless: false,
        children,
    }
}

pub(crate) fn sample_tree() -> ScanTree {
    let root = raw_node(
        "project",
        NodeKind::Directory,
        0,
        vec![
            raw_node(
                "target",
                NodeKind::Directory,
                0,
                vec![raw_node("app.rlib", NodeKind::File, 1_048_576, vec![])],
            ),
            raw_node("clip.mp4", NodeKind::File, 500_000, vec![]),
        ],
    );
    let stats = ScanStats {
        duration_ms: 42,
        hardlink_deduped_count: 3,
        hardlink_saved_bytes: 12_000,
        hidden_space_bytes: Some(2_000_000),
        permission_denied_count: 1,
        ..ScanStats::default()
    };
    pack_tree(PathBuf::from("/Users/dev/project"), root, stats)
}

pub(crate) fn sample_volumes() -> (Vec<VolumeInfo>, Vec<ApfsSnapshotInfo>) {
    let volumes = vec![VolumeInfo {
        name: "Macintosh HD".to_owned(),
        mount_point: PathBuf::from("/"),
        fs_type: "apfs".to_owned(),
        total_bytes: 500_000_000_000,
        available_bytes: 200_000_000_000,
        used_bytes: 300_000_000_000,
        purgeable_bytes: Some(10_000_000_000),
        is_internal: true,
        is_read_only: false,
    }];
    let snapshots = vec![ApfsSnapshotInfo {
        name: "com.apple.TimeMachine.2026-01-01-000000.local".to_owned(),
        volume_path: PathBuf::from("/"),
        is_time_machine: true,
    }];
    (volumes, snapshots)
}

pub(crate) fn sample_findings() -> Vec<BloatFinding> {
    let f = |id, category, safety, rule: &str, bytes, rel: &str| BloatFinding {
        node_id: NodeId(id),
        category,
        safety,
        rule_name: rule.to_owned(),
        reclaimable_bytes: bytes,
        path: PathBuf::from("/work").join(rel),
        relative_path: rel.to_owned(),
    };
    vec![
        f(
            1,
            BloatCategory::RustCargo,
            BloatSafety::Safe,
            "Cargo Build target/",
            2_000_000,
            "target",
        ),
        f(
            2,
            BloatCategory::AiModels,
            BloatSafety::Caution,
            "Ollama Models",
            500_000,
            ".ollama",
        ),
        f(
            3,
            BloatCategory::LargeDownloads,
            BloatSafety::Review,
            "Large Disk Image",
            100_000,
            "installer.dmg",
        ),
    ]
}

pub(crate) fn sample_diff() -> (ScanRecord, ScanRecord, Vec<DirDelta>) {
    let prev = ScanRecord {
        id: 1,
        root_path: "/work".to_owned(),
        scanned_at: 1_700_000_000,
        total_physical_bytes: 1_000_000,
        total_logical_bytes: 1_000_000,
        file_count: 10,
        dir_count: 2,
        volume_total_bytes: None,
        volume_free_bytes: None,
        duration_ms: 10,
    };
    let latest = ScanRecord {
        id: 2,
        scanned_at: 1_700_003_600,
        total_physical_bytes: 1_500_000,
        ..prev.clone()
    };
    let deltas = vec![
        DirDelta {
            rel_path: "target".to_owned(),
            prev_bytes: 200_000,
            curr_bytes: 800_000,
            delta_bytes: 600_000,
        },
        DirDelta {
            rel_path: "cache".to_owned(),
            prev_bytes: 200_000,
            curr_bytes: 100_000,
            delta_bytes: -100_000,
        },
    ];
    (prev, latest, deltas)
}

#[test]
fn test_volumes_table_output_and_empty_state() {
    let (volumes, snapshots) = sample_volumes();
    let mut buf = Vec::new();
    let fda = FullDiskAccessStatus::Granted;
    write_volumes(
        &mut buf,
        &volumes,
        fda,
        &snapshots,
        SizeUnit::Decimal,
        false,
    )
    .expect("write volumes table");
    let text = String::from_utf8(buf).expect("utf8");
    assert!(text.contains("Full Disk Access:         Granted"));
    assert!(text.contains("APFS Local Snapshots (/): 1"));
    assert!(text.contains("Volume") && text.contains("Used%"));
    assert!(text.contains("Macintosh HD") && text.contains("300 GB") && text.contains("60%"));

    let mut empty = Vec::new();
    write_volumes(
        &mut empty,
        &[],
        FullDiskAccessStatus::NotApplicable,
        &[],
        SizeUnit::Decimal,
        false,
    )
    .expect("empty volumes");
    let empty_text = String::from_utf8(empty).expect("utf8");
    assert!(empty_text.contains("No mounted volumes found."));
}

#[test]
fn test_scan_table_binary_output() {
    let tree = sample_tree();
    let mut buf = Vec::new();
    let mode = ScanSyncMode::Full;
    write_scan(&mut buf, &tree, 1, Some(7), mode, SizeUnit::Binary, false).expect("scan table");
    let text = String::from_utf8(buf).expect("utf8");
    assert!(text.contains("Root:              /Users/dev/project"));
    assert!(text.contains("Duration:          42 ms"));
    assert!(text.contains("Hidden Space:"));
    assert!(text.contains("Permission Denied: 1"));
    assert!(text.contains("Saved Snapshot:    #7"));
    assert!(!text.contains("Index Sync:"));
    assert!(text.contains("1.00 MiB") && text.contains("target") && !text.contains("clip.mp4"));
}

#[test]
fn test_bloat_and_diff_table_outputs() {
    let findings = sample_findings();
    let sum = summarize_bloat_safety(&findings);
    assert_eq!(sum.total_bytes, 2_600_000);
    assert_eq!(
        (sum.safe_count, sum.caution_count, sum.review_count),
        (1, 1, 1)
    );

    let mut bloat_buf = Vec::new();
    write_bloat(
        &mut bloat_buf,
        Path::new("/work"),
        &findings,
        2,
        SizeUnit::Decimal,
        false,
    )
    .expect("bloat table");
    let bloat = String::from_utf8(bloat_buf).expect("utf8");
    assert!(bloat.contains("Total Reclaimable: 2.60 MB (3 findings)"));
    assert!(bloat.contains("Cargo Build target/") && !bloat.contains("installer.dmg"));

    let mut missing = Vec::new();
    write_diff(&mut missing, "/work", None, 25, SizeUnit::Decimal, false).expect("missing diff");
    let missing_text = String::from_utf8(missing).expect("utf8");
    assert!(missing_text.contains("fewer than 2 saved snapshots"));

    let diff = sample_diff();
    let mut diff_buf = Vec::new();
    write_diff(
        &mut diff_buf,
        "/work",
        Some(&diff),
        25,
        SizeUnit::Decimal,
        false,
    )
    .expect("diff table");
    let text = String::from_utf8(diff_buf).expect("utf8");
    assert!(text.contains("Net:      +500 KB"));
    assert!(text.contains("+600 KB") && text.contains("-100 KB"));

    let mut zero = Vec::new();
    let p = Path::new("/work");
    write_bloat(&mut zero, p, &findings, 0, SizeUnit::Decimal, false).expect("top zero bloat");
    assert!(
        !String::from_utf8(zero)
            .expect("utf8")
            .contains("No developer or AI")
    );
}
