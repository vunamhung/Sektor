use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use sektor_core::{CoreError, IndexedTree, NodeId, NodeKind, ScanTree, patch_tree};
use sektor_platform::{FsDirtyDir, FsEventCursor, FsReplayResult, collect_fsevents_since};

use crate::incremental_patch::build_dir_patches;
use crate::incremental_plan::{DirtyPlan, PlannedDir, plan_dirty_dirs};
pub use crate::incremental_watch::{LiveWatchHandle, LiveWatchReceiver, start_live_watcher};
use crate::index_store::IndexStore;
use crate::scanner::{attach_volume_stats, make_index_meta};

/// Lightweight preview of how a dirty-directory batch maps onto a scanned root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirtyPreview {
    /// No relevant directories under the scanned root changed.
    UpToDate,
    /// This many coalesced directories require incremental patching.
    PatchDirs(usize),
    /// A full rescan is required (e.g. recursive ancestor change or batch overflow).
    FullRescan,
}

/// Classifies `dirty` against `root` using the same APFS, synthetic-mount, and ignore rules
/// as [`apply_dirty_dirs`].
#[must_use]
pub fn preview_dirty_dirs(
    root: &Path,
    dirty: &[FsDirtyDir],
    ignore_prefixes: &[PathBuf],
) -> DirtyPreview {
    match plan_dirty_dirs(root, dirty, ignore_prefixes) {
        DirtyPlan::UpToDate => DirtyPreview::UpToDate,
        DirtyPlan::Patch(dirs) => DirtyPreview::PatchDirs(dirs.len()),
        DirtyPlan::FullRescan(_) => DirtyPreview::FullRescan,
    }
}

/// Summary metrics describing a single incremental tree patch pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchSummary {
    pub patched_dirs: usize,
    pub rescanned_subtrees: usize,
    pub duration_ms: u64,
}

/// Outcome of applying OS dirty-directory notifications to an existing [`ScanTree`].
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum IncrementalResult {
    UpToDate,
    Patched {
        tree: ScanTree,
        summary: PatchSummary,
    },
    FullRescanRequired(String),
}

/// Outcome of loading a cached binary index and replaying OS filesystem events since its cursor.
#[derive(Debug)]
pub enum CacheSyncOutcome {
    Miss,
    Fresh {
        indexed: IndexedTree,
    },
    Patched {
        indexed: IndexedTree,
        summary: PatchSummary,
    },
    Stale {
        cached: IndexedTree,
        reason: String,
    },
    CachedNoWatcher {
        indexed: IndexedTree,
    },
}

/// Incrementally refreshes `old` for the changed directories reported in `dirty`.
pub fn apply_dirty_dirs(
    old: &ScanTree,
    dirty: &[FsDirtyDir],
    ignore_prefixes: &[PathBuf],
) -> Result<IncrementalResult, CoreError> {
    let started = Instant::now();
    let planned_dirs = match plan_dirty_dirs(&old.root_path, dirty, ignore_prefixes) {
        DirtyPlan::UpToDate => return Ok(IncrementalResult::UpToDate),
        DirtyPlan::FullRescan(reason) => {
            return Ok(IncrementalResult::FullRescanRequired(reason.to_owned()));
        }
        DirtyPlan::Patch(dirs) => dirs,
    };

    let mut target_map: HashMap<NodeId, (PathBuf, bool)> = HashMap::new();
    for planned in &planned_dirs {
        let Some((node_id, abs_path, recursive)) = resolve_target_in_old(old, planned) else {
            return Ok(IncrementalResult::FullRescanRequired(
                "cached tree has no live root node".to_owned(),
            ));
        };
        target_map
            .entry(node_id)
            .and_modify(|(_, rec)| *rec |= recursive)
            .or_insert((abs_path, recursive));
    }

    let mut targets: Vec<(NodeId, PathBuf, bool)> = target_map
        .into_iter()
        .map(|(id, (path, rec))| (id, path, rec))
        .collect();
    targets.sort_by_key(|(id, _, _)| *id);

    let (patches, rescanned_subtrees) = build_dir_patches(old, &targets)?;
    let mut tree = patch_tree(old, &patches);
    attach_volume_stats(&mut tree);
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    tree.stats.duration_ms = duration_ms;

    Ok(IncrementalResult::Patched {
        tree,
        summary: PatchSummary {
            patched_dirs: patches.len(),
            rescanned_subtrees,
            duration_ms,
        },
    })
}

/// Loads a cached index for `root` and catches it up via historical OS filesystem events.
pub fn sync_cached_index(
    root: &Path,
    store: &IndexStore,
    ignore_prefixes: &[PathBuf],
) -> Result<CacheSyncOutcome, CoreError> {
    let Some(mut indexed) = store.load(root)? else {
        return Ok(CacheSyncOutcome::Miss);
    };
    if !indexed.tree.root_path.is_dir() {
        return Ok(CacheSyncOutcome::Miss);
    }
    let since = FsEventCursor {
        event_id: indexed.meta.fsevent_id,
        stream_uuid: indexed.meta.stream_uuid,
    };

    match collect_fsevents_since(&indexed.tree.root_path, since) {
        FsReplayResult::Unavailable => Ok(CacheSyncOutcome::CachedNoWatcher { indexed }),
        FsReplayResult::FullRescanRequired { reason, .. } => Ok(CacheSyncOutcome::Stale {
            cached: indexed,
            reason,
        }),
        FsReplayResult::Changes { dirs, cursor } => {
            if dirs.is_empty() {
                indexed.meta.fsevent_id = cursor.event_id;
                indexed.meta.stream_uuid = cursor.stream_uuid;
                return Ok(CacheSyncOutcome::Fresh { indexed });
            }
            match apply_dirty_dirs(&indexed.tree, &dirs, ignore_prefixes)? {
                IncrementalResult::UpToDate => {
                    indexed.meta.fsevent_id = cursor.event_id;
                    indexed.meta.stream_uuid = cursor.stream_uuid;
                    Ok(CacheSyncOutcome::Fresh { indexed })
                }
                IncrementalResult::Patched { tree, summary } => {
                    let updated = IndexedTree {
                        tree,
                        meta: make_index_meta(Some(cursor)),
                    };
                    if let Err(err) = store.save(&updated) {
                        tracing::warn!(error = %err, "failed to persist incrementally patched index");
                    }
                    Ok(CacheSyncOutcome::Patched {
                        indexed: updated,
                        summary,
                    })
                }
                IncrementalResult::FullRescanRequired(reason) => Ok(CacheSyncOutcome::Stale {
                    cached: indexed,
                    reason,
                }),
            }
        }
    }
}

fn resolve_target_in_old(old: &ScanTree, planned: &PlannedDir) -> Option<(NodeId, PathBuf, bool)> {
    if let Some(id) = find_live_dir(old, &planned.rel_path) {
        return Some((id, planned.abs_path.clone(), planned.recursive));
    }
    let mut cur = planned.rel_path.as_str();
    while let Some((parent, _)) = cur.rsplit_once('/') {
        if let Some(id) = find_live_dir(old, parent) {
            return Some((id, old.full_path(id), false));
        }
        cur = parent;
    }
    let root_id = find_live_dir(old, "")?;
    Some((root_id, old.root_path.clone(), false))
}

fn find_live_dir(tree: &ScanTree, rel: &str) -> Option<NodeId> {
    let id = tree.find_rel_path(rel)?;
    tree.node(id)
        .filter(|n| !n.deleted && n.kind == NodeKind::Directory)
        .map(|_| id)
}

#[cfg(test)]
#[path = "incremental_tests.rs"]
mod tests;
