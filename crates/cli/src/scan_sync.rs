use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::Context as _;
use sektor_core::{ScanTree, SizeUnit};
use sektor_infra::{
    CacheSyncOutcome, IndexStore, make_index_meta, scan_blocking_with_cursor, sync_cached_index,
};
use sektor_platform::FsEventCursor;

use crate::commands::default_data_dir;

/// How a scan result was produced relative to the persisted `.skt` binary index cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanSyncMode {
    /// Performed a full filesystem traversal.
    Full,
    /// Loaded the cached `.skt` index and confirmed no filesystem changes occurred.
    CachedFresh,
    /// Loaded the cached `.skt` index and incrementally patched changed directories.
    IncrementalPatched { dirs: usize, duration_ms: u64 },
    /// Loaded the cached `.skt` index on a platform without an OS change journal.
    CachedOnly,
}

impl ScanSyncMode {
    /// Returns the stable machine-readable identifier used in JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::CachedFresh => "cached_fresh",
            Self::IncrementalPatched { .. } => "incremental_patched",
            Self::CachedOnly => "cached_only",
        }
    }

    /// Returns the human-readable summary label printed in table output.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Full => "Full".to_owned(),
            Self::CachedFresh => "Cached (Up to date)".to_owned(),
            Self::IncrementalPatched { dirs, duration_ms } => {
                let noun = if dirs == 1 { "dir" } else { "dirs" };
                format!("Incremental ({dirs} {noun} patched in {duration_ms} ms)")
            }
            Self::CachedOnly => "Cached (Watcher unavailable)".to_owned(),
        }
    }
}

/// Execution and formatting options for a `scan` invocation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScanOptions {
    pub(crate) top: usize,
    pub(crate) save: bool,
    pub(crate) incremental: bool,
    pub(crate) unit: SizeUnit,
    pub(crate) json: bool,
}

/// Resolves a scan via the cached `.skt` index when fresh/patchable, or performs and persists a full scan.
pub(crate) fn resolve_incremental_scan(
    path: &Path,
    store: &IndexStore,
    cancel: &AtomicBool,
) -> anyhow::Result<(ScanTree, ScanSyncMode)> {
    let mut ignore_prefixes = vec![default_data_dir()];
    let store_dir = store.dir().to_path_buf();
    if !ignore_prefixes.contains(&store_dir) {
        ignore_prefixes.push(store_dir);
    }

    match sync_cached_index(path, store, &ignore_prefixes)
        .with_context(|| format!("failed to sync cached index for '{}'", path.display()))?
    {
        CacheSyncOutcome::Fresh { indexed } => Ok((indexed.tree, ScanSyncMode::CachedFresh)),
        CacheSyncOutcome::Patched { indexed, summary } => Ok((
            indexed.tree,
            ScanSyncMode::IncrementalPatched {
                dirs: summary.patched_dirs,
                duration_ms: summary.duration_ms,
            },
        )),
        CacheSyncOutcome::CachedNoWatcher { indexed } => {
            Ok((indexed.tree, ScanSyncMode::CachedOnly))
        }
        CacheSyncOutcome::Miss | CacheSyncOutcome::Stale { .. } => {
            let (tree, cursor) = scan_blocking_with_cursor(path, cancel, None)
                .with_context(|| format!("failed to scan '{}'", path.display()))?;
            let tree = persist_binary_index(store, tree, cursor)?;
            Ok((tree, ScanSyncMode::Full))
        }
    }
}

/// Saves `tree` and `cursor` into `store` without cloning the tree arena.
pub(crate) fn persist_binary_index(
    store: &IndexStore,
    tree: ScanTree,
    cursor: Option<FsEventCursor>,
) -> anyhow::Result<ScanTree> {
    store
        .save_tree(&tree, make_index_meta(cursor))
        .with_context(|| {
            format!(
                "failed to persist binary index in '{}'",
                store.dir().display()
            )
        })?;
    Ok(tree)
}
