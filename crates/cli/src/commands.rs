use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::Context as _;
use sektor_core::{SizeUnit, detect_bloat};
use sektor_infra::{Database, scan_blocking};
use sektor_platform::{check_full_disk_access, list_apfs_snapshots, list_volumes};

use crate::{Cli, Command, output};

const APP_DATA_SUBDIR: &str = "sektor";
const DB_FILENAME: &str = "app.db";

/// Returns the shared `SQLite` database path (`dirs::data_local_dir()/sektor/app.db`).
pub(crate) fn default_db_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DATA_SUBDIR)
        .join(DB_FILENAME)
}

/// Resolves `path` to its canonical form when accessible, falling back to the input path.
pub(crate) fn resolve_canonical_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Dispatches the parsed CLI subcommand and writes formatted output to `out`.
pub(crate) fn run(cli: &Cli, out: &mut impl Write) -> anyhow::Result<()> {
    let unit = cli.size_unit();
    match &cli.command {
        Command::Volumes => run_volumes(unit, cli.json, out),
        Command::Scan { path, top, save } => run_scan(path, *top, *save, unit, cli.json, out),
        Command::Bloat { path, top } => run_bloat(path, *top, unit, cli.json, out),
        Command::Diff { path, top } => run_diff(path, *top, unit, cli.json, out),
    }
}

fn run_volumes(unit: SizeUnit, json: bool, out: &mut impl Write) -> anyhow::Result<()> {
    let volumes = list_volumes();
    let fda = check_full_disk_access();
    let snapshots = list_apfs_snapshots(Path::new("/"));
    output::write_volumes(out, &volumes, fda, &snapshots, unit, json)
}

fn run_scan(
    path: &Path,
    top: usize,
    save: bool,
    unit: SizeUnit,
    json: bool,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let cancel = AtomicBool::new(false);
    let tree = scan_blocking(path, &cancel, None)
        .with_context(|| format!("failed to scan '{}'", path.display()))?;

    let saved_scan_id = if save {
        let db_path = default_db_path();
        let db = Database::open(&db_path)
            .with_context(|| format!("failed to open database at '{}'", db_path.display()))?;
        let scan_id = db
            .save_scan(&tree)
            .context("failed to persist scan snapshot")?;
        Some(scan_id)
    } else {
        None
    };

    output::write_scan(out, &tree, top, saved_scan_id, unit, json)
}

fn run_bloat(
    path: &Path,
    top: usize,
    unit: SizeUnit,
    json: bool,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let cancel = AtomicBool::new(false);
    let tree = scan_blocking(path, &cancel, None)
        .with_context(|| format!("failed to scan '{}'", path.display()))?;
    let findings = detect_bloat(&tree);
    output::write_bloat(out, &tree.root_path, &findings, top, unit, json)
}

fn run_diff(
    path: &Path,
    top: usize,
    unit: SizeUnit,
    json: bool,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let canonical = resolve_canonical_path(path);
    let root_str = canonical.to_string_lossy();
    let db_path = default_db_path();
    let db = Database::open(&db_path)
        .with_context(|| format!("failed to open database at '{}'", db_path.display()))?;
    let diff = db
        .latest_diff_for_root(&root_str)
        .with_context(|| format!("failed to load snapshot diff for '{root_str}'"))?;
    output::write_diff(out, &root_str, diff.as_ref(), top, unit, json)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn test_run_scan_and_bloat_on_temp_workspace() {
        let dir = tempfile::tempdir().expect("create tempdir");
        fs::write(dir.path().join("Cargo.toml"), b"[package]\nname = \"x\"\n")
            .expect("write Cargo.toml");
        let target = dir.path().join("target");
        fs::create_dir(&target).expect("create target dir");
        fs::write(target.join("debug.rlib"), vec![b'z'; 8_192]).expect("write rlib");

        let canonical = resolve_canonical_path(dir.path());
        assert!(canonical.is_absolute());

        let scan_cli = Cli {
            binary: false,
            json: true,
            command: Command::Scan {
                path: dir.path().to_path_buf(),
                top: 10,
                save: false,
            },
        };
        let mut scan_out = Vec::new();
        run(&scan_cli, &mut scan_out).expect("run scan command");
        let scan_json: serde_json::Value = serde_json::from_slice(&scan_out).expect("scan json");
        assert_eq!(scan_json["root_path"], canonical.to_string_lossy().as_ref());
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
}
