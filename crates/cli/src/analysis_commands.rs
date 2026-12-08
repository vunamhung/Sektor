use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::Context as _;
use sektor_core::{ScanTree, SizeUnit, find_largest_files};
use sektor_infra::{IndexStore, find_duplicate_files, scan_blocking_with_cursor};

use crate::commands::default_index_store;
use crate::output::{self, AnalysisMeta};
use crate::scan_sync::{ScanSyncMode, resolve_incremental_scan};

const BYTES_PER_DECIMAL_MB: u64 = 1_000_000;

/// Execution and formatting options for `largest` and `dupes` subcommands.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AnalysisOptions {
    pub(crate) min_mb: u64,
    pub(crate) top: usize,
    pub(crate) incremental: bool,
    pub(crate) unit: SizeUnit,
    pub(crate) json: bool,
}

impl AnalysisOptions {
    const fn min_bytes(self) -> u64 {
        self.min_mb.saturating_mul(BYTES_PER_DECIMAL_MB)
    }
}

/// Scans `path` (or syncs its cached index) and prints the largest locally-resident files.
pub(crate) fn run_largest(
    path: &Path,
    opts: AnalysisOptions,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let store = default_index_store();
    run_largest_with_store(path, opts, &store, out)?;
    Ok(())
}

/// Executes `largest` using an explicit [`IndexStore`], returning the scan sync mode.
pub(crate) fn run_largest_with_store(
    path: &Path,
    opts: AnalysisOptions,
    store: &IndexStore,
    out: &mut impl Write,
) -> anyhow::Result<ScanSyncMode> {
    let cancel = AtomicBool::new(false);
    let (tree, sync_mode) = resolve_analysis_tree(path, opts.incremental, store, &cancel)?;
    let min_bytes = opts.min_bytes();
    let entries = find_largest_files(&tree, min_bytes, opts.top);
    let meta = AnalysisMeta {
        root_path: &tree.root_path,
        min_bytes,
        top: opts.top,
        sync_mode,
        unit: opts.unit,
        json: opts.json,
    };
    output::write_largest(out, &meta, &entries)?;
    Ok(sync_mode)
}

/// Scans `path` (or syncs its cached index) and prints content-identical duplicate file groups.
pub(crate) fn run_dupes(
    path: &Path,
    opts: AnalysisOptions,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let store = default_index_store();
    run_dupes_with_store(path, opts, &store, out)?;
    Ok(())
}

/// Executes `dupes` using an explicit [`IndexStore`], returning the scan sync mode.
pub(crate) fn run_dupes_with_store(
    path: &Path,
    opts: AnalysisOptions,
    store: &IndexStore,
    out: &mut impl Write,
) -> anyhow::Result<ScanSyncMode> {
    let cancel = AtomicBool::new(false);
    let (tree, sync_mode) = resolve_analysis_tree(path, opts.incremental, store, &cancel)?;
    let min_bytes = opts.min_bytes();
    let groups = find_duplicate_files(&tree, min_bytes, opts.top, &cancel);
    let meta = AnalysisMeta {
        root_path: &tree.root_path,
        min_bytes,
        top: opts.top,
        sync_mode,
        unit: opts.unit,
        json: opts.json,
    };
    output::write_dupes(out, &meta, &groups)?;
    Ok(sync_mode)
}

fn resolve_analysis_tree(
    path: &Path,
    incremental: bool,
    store: &IndexStore,
    cancel: &AtomicBool,
) -> anyhow::Result<(ScanTree, ScanSyncMode)> {
    if incremental {
        resolve_incremental_scan(path, store, cancel)
    } else {
        let (tree, _cursor) = scan_blocking_with_cursor(path, cancel, None)
            .with_context(|| format!("failed to scan '{}'", path.display()))?;
        Ok((tree, ScanSyncMode::Full))
    }
}

#[cfg(test)]
#[path = "analysis_commands_tests.rs"]
mod tests;
