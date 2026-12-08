use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::Context as _;
use sektor_core::{SizeUnit, detect_bloat};
use sektor_infra::{Database, IndexStore, scan_blocking, scan_blocking_with_cursor};
use sektor_platform::{check_full_disk_access, list_apfs_snapshots, list_volumes};

use crate::analysis_commands::{AnalysisOptions, run_dupes, run_largest};
pub use crate::scan_sync::ScanSyncMode;
use crate::scan_sync::{ScanOptions, persist_binary_index, resolve_incremental_scan};
use crate::{Cli, Command, output};

const APP_DATA_SUBDIR: &str = "sektor";
const DB_FILENAME: &str = "app.db";

/// Returns Sektor's shared local data directory (`dirs::data_local_dir()/sektor`).
pub(crate) fn default_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DATA_SUBDIR)
}

/// Returns the shared `SQLite` database path (`dirs::data_local_dir()/sektor/app.db`).
pub(crate) fn default_db_path() -> PathBuf {
    default_data_dir().join(DB_FILENAME)
}

/// Returns the shared `.skt` binary index store under Sektor's local data directory.
pub(crate) fn default_index_store() -> IndexStore {
    IndexStore::new(IndexStore::default_dir(APP_DATA_SUBDIR))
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
        Command::Scan {
            path,
            top,
            save,
            incremental,
        } => {
            let opts = ScanOptions {
                top: *top,
                save: *save,
                incremental: *incremental,
                unit,
                json: cli.json,
            };
            run_scan(path, opts, out)
        }
        Command::Bloat { path, top } => run_bloat(path, *top, unit, cli.json, out),
        Command::Diff { path, top } => run_diff(path, *top, unit, cli.json, out),
        Command::Largest {
            path,
            min_mb,
            top,
            incremental,
        } => {
            let opts = AnalysisOptions {
                min_mb: *min_mb,
                top: *top,
                incremental: *incremental,
                unit,
                json: cli.json,
            };
            run_largest(path, opts, out)
        }
        Command::Dupes {
            path,
            min_mb,
            top,
            incremental,
        } => {
            let opts = AnalysisOptions {
                min_mb: *min_mb,
                top: *top,
                incremental: *incremental,
                unit,
                json: cli.json,
            };
            run_dupes(path, opts, out)
        }
    }
}

fn run_volumes(unit: SizeUnit, json: bool, out: &mut impl Write) -> anyhow::Result<()> {
    let volumes = list_volumes();
    let fda = check_full_disk_access();
    let snapshots = list_apfs_snapshots(Path::new("/"));
    output::write_volumes(out, &volumes, fda, &snapshots, unit, json)
}

fn run_scan(path: &Path, opts: ScanOptions, out: &mut impl Write) -> anyhow::Result<()> {
    let store = default_index_store();
    let db_path = default_db_path();
    run_scan_with_store(path, opts, &store, &db_path, out)?;
    Ok(())
}

/// Executes a scan using an explicit [`IndexStore`] and database path, returning its sync mode.
pub(crate) fn run_scan_with_store(
    path: &Path,
    opts: ScanOptions,
    store: &IndexStore,
    db_path: &Path,
    out: &mut impl Write,
) -> anyhow::Result<ScanSyncMode> {
    let cancel = AtomicBool::new(false);
    let (tree, sync_mode) = if opts.incremental {
        resolve_incremental_scan(path, store, &cancel)?
    } else {
        let (tree, cursor) = scan_blocking_with_cursor(path, &cancel, None)
            .with_context(|| format!("failed to scan '{}'", path.display()))?;
        let tree = if opts.save {
            persist_binary_index(store, tree, cursor)?
        } else {
            tree
        };
        (tree, ScanSyncMode::Full)
    };

    let saved_scan_id = if opts.save {
        let db = Database::open(db_path)
            .with_context(|| format!("failed to open database at '{}'", db_path.display()))?;
        let scan_id = db
            .save_scan(&tree)
            .context("failed to persist scan snapshot")?;
        Some(scan_id)
    } else {
        None
    };

    output::write_scan(
        out,
        &tree,
        opts.top,
        saved_scan_id,
        sync_mode,
        opts.unit,
        opts.json,
    )?;
    Ok(sync_mode)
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
#[path = "commands_tests.rs"]
mod tests;
