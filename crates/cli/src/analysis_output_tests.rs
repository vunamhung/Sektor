use std::path::{Path, PathBuf};

use sektor_core::{
    DuplicateFile, DuplicateGroup, FileCategory, LargestFileEntry, NodeId, NodeKind, RawTreeNode,
    ScanStats, ScanTree, SizeUnit, pack_tree,
};

use crate::commands::ScanSyncMode;
use crate::output::{AnalysisMeta, write_dupes, write_largest, write_scan};

fn make_raw_file(name: &str, physical: u64, logical: u64, cloud_dataless: bool) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::File,
        physical_size: physical,
        logical_size: logical,
        modified_epoch: 1_700_000_000,
        permission_denied: false,
        cloud_dataless,
        children: Vec::new(),
    }
}

fn tree_with_optional_stats(
    dataless_files: usize,
    purgeable_bytes: Option<u64>,
    clone_overlap_bytes: Option<u64>,
) -> ScanTree {
    let mut children = vec![make_raw_file("local.bin", 2_000_000, 2_000_000, false)];
    for idx in 0..dataless_files {
        children.push(make_raw_file(
            &format!("cloud_{idx}.mov"),
            0,
            1_500_000,
            true,
        ));
    }
    let root = RawTreeNode {
        name: "workspace".to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 1_700_000_000,
        permission_denied: false,
        cloud_dataless: false,
        children,
    };
    let stats = ScanStats {
        duration_ms: 15,
        purgeable_bytes,
        clone_overlap_bytes,
        ..ScanStats::default()
    };
    pack_tree(PathBuf::from("/Users/dev/workspace"), root, stats)
}

fn render_scan(tree: &ScanTree, saved_id: Option<i64>, unit: SizeUnit, json: bool) -> String {
    let mut buf = Vec::new();
    write_scan(&mut buf, tree, 10, saved_id, ScanSyncMode::Full, unit, json).expect("write_scan");
    String::from_utf8(buf).expect("utf8")
}

fn dupe_file(id: u32, rel: &str, modified_epoch: i64) -> DuplicateFile {
    DuplicateFile {
        node_id: NodeId(id),
        relative_path: rel.to_owned(),
        modified_epoch,
    }
}

#[test]
fn test_scan_output_displays_purgeable_clone_overlap_and_cloud_dataless() {
    let tree = tree_with_optional_stats(2, Some(5_000_000), Some(1_200_000));
    let text = render_scan(&tree, None, SizeUnit::Decimal, false);
    assert!(text.contains("Purgeable:         5.00 MB"));
    assert!(text.contains("Clone Overlap:     1.20 MB"));
    assert!(text.contains("Cloud Dataless:    2 files (3.00 MB logical)"));

    let single = tree_with_optional_stats(1, Some(1_048_576), Some(2_097_152));
    let binary_text = render_scan(&single, None, SizeUnit::Binary, false);
    assert!(binary_text.contains("Purgeable:         1.00 MiB"));
    assert!(binary_text.contains("Clone Overlap:     2.00 MiB"));
    assert!(binary_text.contains("Cloud Dataless:    1 file (1.43 MiB logical)"));

    let json_text = render_scan(&tree, Some(4), SizeUnit::Decimal, true);
    let parsed: serde_json::Value = serde_json::from_str(&json_text).expect("valid json");
    assert_eq!(parsed["root_path"], "/Users/dev/workspace");
    assert_eq!(parsed["saved_scan_id"], 4);
    assert_eq!(parsed["sync_mode"], "full");
    assert_eq!(parsed["stats"]["purgeable_bytes"], 5_000_000);
    assert_eq!(parsed["stats"]["clone_overlap_bytes"], 1_200_000);
    assert_eq!(parsed["stats"]["dataless_file_count"], 2);
    assert_eq!(parsed["stats"]["dataless_logical_bytes"], 3_000_000);
}

#[test]
fn test_scan_output_hides_zero_or_none_optional_stats() {
    let tree = tree_with_optional_stats(0, Some(0), Some(0));
    let text = render_scan(&tree, None, SizeUnit::Decimal, false);
    assert!(!text.contains("Purgeable:"));
    assert!(!text.contains("Clone Overlap:"));
    assert!(!text.contains("Cloud Dataless:"));
}

#[test]
fn test_largest_table_and_json_output_and_empty_state() {
    let entries = vec![
        LargestFileEntry {
            node_id: NodeId(2),
            name: "movie.mp4".to_owned(),
            relative_path: "media/movie.mp4".to_owned(),
            physical_size: 2_097_152,
            logical_size: 2_097_152,
            modified_epoch: 1_700_000_000,
            category: FileCategory::Media,
        },
        LargestFileEntry {
            node_id: NodeId(3),
            name: "dump.tar".to_owned(),
            relative_path: "backup/dump.tar".to_owned(),
            physical_size: 1_048_576,
            logical_size: 1_048_576,
            modified_epoch: 1_700_000_000,
            category: FileCategory::Archives,
        },
    ];
    let meta = AnalysisMeta {
        root_path: Path::new("/work"),
        min_bytes: 1_000_000,
        top: 25,
        sync_mode: ScanSyncMode::CachedFresh,
        unit: SizeUnit::Binary,
        json: false,
    };

    let mut table_buf = Vec::new();
    write_largest(&mut table_buf, &meta, &entries).expect("largest table");
    let text = String::from_utf8(table_buf).expect("utf8");
    assert!(text.contains("Root:        /work"));
    assert!(text.contains("Matched:     2 files (3.00 MiB)"));
    assert!(text.contains("Index Sync:  Cached (Up to date)"));
    assert!(text.contains("2.00 MiB") && text.contains("media/movie.mp4"));
    assert!(text.contains("1.00 MiB") && text.contains("backup/dump.tar"));

    let mut json_buf = Vec::new();
    let json_meta = AnalysisMeta { json: true, ..meta };
    write_largest(&mut json_buf, &json_meta, &entries).expect("largest json");
    let parsed: serde_json::Value = serde_json::from_slice(&json_buf).expect("valid json");
    assert_eq!(parsed["root_path"], "/work");
    assert_eq!(parsed["sync_mode"], "cached_fresh");
    assert_eq!(parsed["min_bytes"], 1_000_000);
    assert_eq!(parsed["total_bytes"], 3_145_728);
    assert_eq!(parsed["file_count"], 2);
    assert_eq!(parsed["files"][0]["relative_path"], "media/movie.mp4");

    let mut empty_buf = Vec::new();
    write_largest(&mut empty_buf, &meta, &[]).expect("empty largest");
    assert!(
        String::from_utf8(empty_buf)
            .expect("utf8")
            .contains("No locally-resident files at or above")
    );

    let mut zero_buf = Vec::new();
    let zero_meta = AnalysisMeta { top: 0, ..meta };
    write_largest(&mut zero_buf, &zero_meta, &[]).expect("top zero largest");
    assert!(
        !String::from_utf8(zero_buf)
            .expect("utf8")
            .contains("No locally-resident files")
    );
}

#[test]
fn test_dupes_table_and_json_output_and_empty_state() {
    let groups = vec![
        DuplicateGroup {
            size_bytes: 1_048_576,
            reclaimable_bytes: 2_097_152,
            files: vec![
                dupe_file(4, "a/iso.img", 1_700_000_100),
                dupe_file(5, "b/iso.img", 1_700_000_050),
                dupe_file(6, "c/iso.img", 1_700_000_000),
            ],
        },
        DuplicateGroup {
            size_bytes: 524_288,
            reclaimable_bytes: 524_288,
            files: vec![
                dupe_file(7, "d/doc.pdf", 1_700_000_200),
                dupe_file(8, "e/doc.pdf", 1_700_000_150),
            ],
        },
    ];
    let meta = AnalysisMeta {
        root_path: Path::new("/work"),
        min_bytes: 1_000_000,
        top: 25,
        sync_mode: ScanSyncMode::IncrementalPatched {
            dirs: 2,
            duration_ms: 8,
        },
        unit: SizeUnit::Binary,
        json: false,
    };

    let mut table_buf = Vec::new();
    write_dupes(&mut table_buf, &meta, &groups).expect("dupes table");
    let text = String::from_utf8(table_buf).expect("utf8");
    assert!(text.contains("Duplicate Groups:  2 (5 files)"));
    assert!(text.contains("Reclaimable:       2.50 MiB"));
    assert!(text.contains("Index Sync:        Incremental (2 dirs patched in 8 ms)"));
    assert!(text.contains("#1") && text.contains("#2") && text.contains("1.00 MiB"));
    assert!(text.contains("a/iso.img") && text.contains("b/iso.img") && text.contains("e/doc.pdf"));

    let mut json_buf = Vec::new();
    let json_meta = AnalysisMeta { json: true, ..meta };
    write_dupes(&mut json_buf, &json_meta, &groups).expect("dupes json");
    let parsed: serde_json::Value = serde_json::from_slice(&json_buf).expect("valid json");
    assert_eq!(parsed["root_path"], "/work");
    assert_eq!(parsed["sync_mode"], "incremental_patched");
    assert_eq!(parsed["group_count"], 2);
    assert_eq!(parsed["duplicate_file_count"], 5);
    assert_eq!(parsed["total_reclaimable_bytes"], 2_621_440);
    assert_eq!(
        parsed["groups"][1]["files"][0]["relative_path"],
        "d/doc.pdf"
    );

    let mut empty_buf = Vec::new();
    write_dupes(&mut empty_buf, &meta, &[]).expect("empty dupes");
    assert!(
        String::from_utf8(empty_buf)
            .expect("utf8")
            .contains("No duplicate files at or above")
    );

    let mut zero_buf = Vec::new();
    let zero_meta = AnalysisMeta { top: 0, ..meta };
    write_dupes(&mut zero_buf, &zero_meta, &[]).expect("top zero dupes");
    assert!(
        !String::from_utf8(zero_buf)
            .expect("utf8")
            .contains("No duplicate files")
    );
}
