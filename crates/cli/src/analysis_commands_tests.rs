use std::fs;
use std::path::Path;

use sektor_core::SizeUnit;
use sektor_infra::IndexStore;

use super::{AnalysisOptions, run_dupes_with_store, run_largest_with_store};
use crate::commands::{ScanSyncMode, resolve_canonical_path, run};
use crate::{Cli, Command};

const ONE_MIB: usize = 1_048_576;

fn create_duplicate_fixture(root: &Path) {
    fs::create_dir_all(root.join("a")).expect("create a");
    fs::create_dir_all(root.join("b")).expect("create b");
    fs::create_dir_all(root.join("c")).expect("create c");
    fs::create_dir_all(root.join("media")).expect("create media");

    let mut dup_payload = vec![0x5Au8; ONE_MIB];
    dup_payload[0] = 0x11;
    dup_payload[ONE_MIB - 1] = 0x22;
    fs::write(root.join("a/dup.bin"), &dup_payload).expect("write a/dup.bin");
    fs::write(root.join("b/dup_copy.bin"), &dup_payload).expect("write b/dup_copy.bin");

    let mut different_payload = dup_payload;
    different_payload[ONE_MIB / 2] ^= 0xFF;
    fs::write(root.join("c/different.bin"), &different_payload).expect("write c/different.bin");

    fs::write(root.join("media/big.mp4"), vec![0x33u8; 1_500_000]).expect("write big.mp4");
    fs::write(root.join("notes.txt"), b"tiny file").expect("write notes.txt");
}

#[test]
fn test_run_largest_end_to_end_json_and_table() {
    let dir = tempfile::tempdir().expect("create tempdir");
    create_duplicate_fixture(dir.path());
    let canonical = resolve_canonical_path(dir.path());

    let json_cli = Cli {
        binary: false,
        json: true,
        command: Command::Largest {
            path: dir.path().to_path_buf(),
            min_mb: 1,
            top: 2,
            incremental: false,
        },
    };
    let mut json_out = Vec::new();
    run(&json_cli, &mut json_out).expect("run largest json");
    let parsed: serde_json::Value = serde_json::from_slice(&json_out).expect("valid json");
    assert_eq!(parsed["root_path"], canonical.to_string_lossy().as_ref());
    assert_eq!(parsed["sync_mode"], "full");
    assert_eq!(parsed["min_bytes"], 1_000_000);
    assert_eq!(parsed["file_count"], 2);
    assert_eq!(parsed["files"][0]["relative_path"], "media/big.mp4");

    let table_cli = Cli {
        binary: true,
        json: false,
        command: Command::Largest {
            path: dir.path().to_path_buf(),
            min_mb: 1,
            top: 5,
            incremental: false,
        },
    };
    let mut table_out = Vec::new();
    run(&table_cli, &mut table_out).expect("run largest binary table");
    let rendered = String::from_utf8(table_out).expect("utf8");
    assert!(rendered.contains("media/big.mp4"));
    assert!(rendered.contains("MiB"));
    assert!(!rendered.contains("notes.txt"));
}

#[test]
fn test_run_dupes_end_to_end_on_tempdir_with_real_duplicates() {
    let dir = tempfile::tempdir().expect("create tempdir");
    create_duplicate_fixture(dir.path());
    let canonical = resolve_canonical_path(dir.path());

    let json_cli = Cli {
        binary: false,
        json: true,
        command: Command::Dupes {
            path: dir.path().to_path_buf(),
            min_mb: 1,
            top: 10,
            incremental: false,
        },
    };
    let mut json_out = Vec::new();
    run(&json_cli, &mut json_out).expect("run dupes json");
    let parsed: serde_json::Value = serde_json::from_slice(&json_out).expect("valid json");
    assert_eq!(parsed["root_path"], canonical.to_string_lossy().as_ref());
    assert_eq!(parsed["sync_mode"], "full");
    assert_eq!(parsed["min_bytes"], 1_000_000);
    assert_eq!(parsed["group_count"], 1);
    assert_eq!(parsed["duplicate_file_count"], 2);
    assert_eq!(parsed["total_reclaimable_bytes"], ONE_MIB as u64);
    assert_eq!(parsed["groups"][0]["size_bytes"], ONE_MIB as u64);

    let paths: Vec<&str> = parsed["groups"][0]["files"]
        .as_array()
        .expect("files array")
        .iter()
        .filter_map(|item| item["relative_path"].as_str())
        .collect();
    assert!(paths.contains(&"a/dup.bin"));
    assert!(paths.contains(&"b/dup_copy.bin"));
    assert!(!paths.contains(&"c/different.bin"));

    let table_cli = Cli {
        binary: true,
        json: false,
        command: Command::Dupes {
            path: dir.path().to_path_buf(),
            min_mb: 1,
            top: 10,
            incremental: false,
        },
    };
    let mut table_out = Vec::new();
    run(&table_cli, &mut table_out).expect("run dupes binary table");
    let rendered = String::from_utf8(table_out).expect("utf8");
    assert!(rendered.contains("Duplicate Groups:  1 (2 files)"));
    assert!(rendered.contains("Reclaimable:       1.00 MiB"));
    assert!(rendered.contains("#1"));
    assert!(rendered.contains("a/dup.bin"));
    assert!(rendered.contains("b/dup_copy.bin"));
    assert!(!rendered.contains("c/different.bin"));
}

#[test]
fn test_run_largest_and_dupes_incremental_warms_and_reuses_cache() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let workspace = tmp.path().join("workspace");
    create_duplicate_fixture(&workspace);

    let store = IndexStore::new(tmp.path().join("indexes"));
    let opts = AnalysisOptions {
        min_mb: 1,
        top: 10,
        incremental: true,
        unit: SizeUnit::Decimal,
        json: true,
    };

    let mut first_out = Vec::new();
    let first_mode = run_largest_with_store(&workspace, opts, &store, &mut first_out)
        .expect("first incremental largest");
    assert_eq!(first_mode, ScanSyncMode::Full);
    assert!(store.load(&workspace).expect("load warmed index").is_some());
    let first_json: serde_json::Value = serde_json::from_slice(&first_out).expect("largest json");
    assert_eq!(first_json["sync_mode"], "full");
    assert_eq!(first_json["file_count"], 4);

    let mut dupes_out = Vec::new();
    let second_mode =
        run_dupes_with_store(&workspace, opts, &store, &mut dupes_out).expect("incremental dupes");
    #[cfg(target_os = "macos")]
    assert!(matches!(
        second_mode,
        ScanSyncMode::CachedFresh | ScanSyncMode::IncrementalPatched { .. }
    ));
    #[cfg(not(target_os = "macos"))]
    assert_eq!(second_mode, ScanSyncMode::CachedOnly);

    let dupes_json: serde_json::Value = serde_json::from_slice(&dupes_out).expect("dupes json");
    assert_eq!(dupes_json["sync_mode"], second_mode.as_str());
    assert_eq!(dupes_json["group_count"], 1);
    assert_eq!(dupes_json["duplicate_file_count"], 2);
}
