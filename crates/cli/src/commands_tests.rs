use std::fs;
use std::path::Path;

use sektor_core::SizeUnit;
use sektor_infra::IndexStore;

use super::{
    ScanOptions, ScanSyncMode, default_data_dir, default_db_path, resolve_canonical_path, run,
    run_scan_with_store,
};
use crate::output::write_scan;
use crate::output_tests::sample_tree;
use crate::{Cli, Command};

fn create_sample_workspace(root: &Path) {
    fs::create_dir_all(root.join("target")).expect("create target dir");
    fs::write(root.join("Cargo.toml"), b"[package]\nname = \"x\"\n").expect("write Cargo.toml");
    fs::write(root.join("target/debug.rlib"), vec![b'z'; 8_192]).expect("write rlib");
}

#[test]
fn test_run_scan_and_bloat_on_temp_workspace() {
    let dir = tempfile::tempdir().expect("create tempdir");
    create_sample_workspace(dir.path());

    let canonical = resolve_canonical_path(dir.path());
    assert!(canonical.is_absolute());
    assert!(default_db_path().starts_with(default_data_dir()));

    let scan_cli = Cli {
        binary: false,
        json: true,
        command: Command::Scan {
            path: dir.path().to_path_buf(),
            top: 10,
            save: false,
            incremental: false,
        },
    };
    let mut scan_out = Vec::new();
    run(&scan_cli, &mut scan_out).expect("run scan command");
    let scan_json: serde_json::Value = serde_json::from_slice(&scan_out).expect("scan json");
    assert_eq!(scan_json["root_path"], canonical.to_string_lossy().as_ref());
    assert_eq!(scan_json["sync_mode"], "full");
    assert_eq!(scan_json["stats"]["file_count"], 2);
    assert_eq!(scan_json["top_children"][0]["name"], "target");

    let bloat_cli = Cli {
        binary: false,
        json: true,
        command: Command::Bloat {
            path: dir.path().to_path_buf(),
            top: 10,
        },
    };
    let mut bloat_out = Vec::new();
    run(&bloat_cli, &mut bloat_out).expect("run bloat command");
    let bloat_json: serde_json::Value = serde_json::from_slice(&bloat_out).expect("bloat json");
    assert_eq!(bloat_json["total_findings"], 1);
    assert_eq!(
        bloat_json["findings"][0]["rule_name"],
        "Cargo Build target/"
    );
}

#[test]
fn test_run_scan_with_store_incremental_warms_and_hits_cache() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let workspace = tmp.path().join("workspace");
    create_sample_workspace(&workspace);

    let store = IndexStore::new(tmp.path().join("indexes"));
    let db_path = tmp.path().join("app.db");
    let opts = ScanOptions {
        top: 10,
        save: false,
        incremental: true,
        unit: SizeUnit::Decimal,
        json: true,
    };

    let mut first_out = Vec::new();
    let first_mode = run_scan_with_store(&workspace, opts, &store, &db_path, &mut first_out)
        .expect("first incremental scan");
    assert_eq!(first_mode, ScanSyncMode::Full);
    let first_json: serde_json::Value = serde_json::from_slice(&first_out).expect("first json");
    assert_eq!(first_json["sync_mode"], "full");
    assert_eq!(first_json["stats"]["file_count"], 2);
    assert!(store.load(&workspace).expect("load warmed index").is_some());

    let mut second_out = Vec::new();
    let second_mode = run_scan_with_store(&workspace, opts, &store, &db_path, &mut second_out)
        .expect("second incremental scan");
    #[cfg(target_os = "macos")]
    assert!(matches!(
        second_mode,
        ScanSyncMode::CachedFresh | ScanSyncMode::IncrementalPatched { .. }
    ));
    #[cfg(not(target_os = "macos"))]
    assert_eq!(second_mode, ScanSyncMode::CachedOnly);

    let second_json: serde_json::Value = serde_json::from_slice(&second_out).expect("second json");
    assert_eq!(second_json["sync_mode"], second_mode.as_str());
    assert_eq!(second_json["stats"]["file_count"], 2);

    let mut table_out = Vec::new();
    let table_opts = ScanOptions {
        json: false,
        ..opts
    };
    let table_mode = run_scan_with_store(&workspace, table_opts, &store, &db_path, &mut table_out)
        .expect("incremental table scan");
    let rendered = String::from_utf8(table_out).expect("utf8");
    assert!(rendered.contains(&format!("Index Sync:        {}", table_mode.label())));
}

#[test]
fn test_run_scan_with_store_save_persists_db_and_binary_index() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let workspace = tmp.path().join("workspace");
    create_sample_workspace(&workspace);

    let store = IndexStore::new(tmp.path().join("indexes"));
    let db_path = tmp.path().join("app.db");
    let save_opts = ScanOptions {
        top: 10,
        save: true,
        incremental: false,
        unit: SizeUnit::Decimal,
        json: true,
    };

    let mut out = Vec::new();
    let mode =
        run_scan_with_store(&workspace, save_opts, &store, &db_path, &mut out).expect("save scan");
    assert_eq!(mode, ScanSyncMode::Full);
    let parsed: serde_json::Value = serde_json::from_slice(&out).expect("scan json");
    assert!(parsed["saved_scan_id"].as_i64().is_some());
    assert_eq!(parsed["sync_mode"], "full");
    assert!(store.load(&workspace).expect("load saved index").is_some());

    let mut next_out = Vec::new();
    let inc_opts = ScanOptions {
        save: false,
        incremental: true,
        ..save_opts
    };
    let next_mode = run_scan_with_store(&workspace, inc_opts, &store, &db_path, &mut next_out)
        .expect("follow-up incremental scan");
    assert_ne!(next_mode, ScanSyncMode::Full);
}

#[test]
fn test_scan_sync_mode_labels_and_table_line() {
    assert_eq!(ScanSyncMode::Full.as_str(), "full");
    assert_eq!(ScanSyncMode::CachedFresh.as_str(), "cached_fresh");
    assert_eq!(
        ScanSyncMode::IncrementalPatched {
            dirs: 3,
            duration_ms: 12
        }
        .as_str(),
        "incremental_patched"
    );
    assert_eq!(ScanSyncMode::CachedOnly.as_str(), "cached_only");
    assert_eq!(
        ScanSyncMode::IncrementalPatched {
            dirs: 1,
            duration_ms: 4
        }
        .label(),
        "Incremental (1 dir patched in 4 ms)"
    );
    assert_eq!(
        ScanSyncMode::IncrementalPatched {
            dirs: 3,
            duration_ms: 12
        }
        .label(),
        "Incremental (3 dirs patched in 12 ms)"
    );

    let tree = sample_tree();
    let mut patched_buf = Vec::new();
    write_scan(
        &mut patched_buf,
        &tree,
        1,
        None,
        ScanSyncMode::IncrementalPatched {
            dirs: 3,
            duration_ms: 12,
        },
        SizeUnit::Decimal,
        false,
    )
    .expect("patched table");
    let patched_text = String::from_utf8(patched_buf).expect("utf8");
    assert!(patched_text.contains("Index Sync:        Incremental (3 dirs patched in 12 ms)"));

    let mut cached_buf = Vec::new();
    write_scan(
        &mut cached_buf,
        &tree,
        1,
        None,
        ScanSyncMode::CachedFresh,
        SizeUnit::Decimal,
        false,
    )
    .expect("cached table");
    let cached_text = String::from_utf8(cached_buf).expect("utf8");
    assert!(cached_text.contains("Index Sync:        Cached (Up to date)"));
}
