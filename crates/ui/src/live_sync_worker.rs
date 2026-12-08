use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use sektor_core::{BloatFinding, IndexMeta, NodeId, ScanTree, detect_bloat};
use sektor_infra::{IncrementalResult, IndexStore, PatchSummary, apply_dirty_dirs};
use sektor_platform::{FsDirtyDir, FsEventCursor, FsReplayResult, collect_fsevents_since};

use crate::state::format_duration_ms;

/// Cached `.skt` tree payload hydrated off-thread along with precomputed bloat findings.
pub(crate) struct CachedTree {
    pub(crate) tree: Arc<ScanTree>,
    pub(crate) meta: IndexMeta,
    pub(crate) findings: Vec<BloatFinding>,
}

/// Bundled data for applying an incrementally patched tree onto [`crate::WorkspaceView`].
pub(crate) struct PatchPayload {
    pub(crate) tree: Arc<ScanTree>,
    pub(crate) findings: Vec<BloatFinding>,
    pub(crate) cursor: Option<FsEventCursor>,
    pub(crate) summary: PatchSummary,
}

/// Result of off-thread historical OS event catch-up against a hydrated cached tree.
pub(crate) enum CatchupOutcome {
    UpToDate(FsEventCursor),
    Patched(PatchPayload),
    FullRescanRequired(String),
    Unavailable,
}

/// Result of applying a live coalesced OS watcher batch off-thread.
pub(crate) enum LivePatchOutcome {
    UpToDate,
    Patched {
        tree: Arc<ScanTree>,
        findings: Vec<BloatFinding>,
        summary: PatchSummary,
    },
    FullRescanRequired(String),
    Failed,
}

/// Loads a cached `.skt` index from disk and computes bloat findings off-thread.
pub(crate) fn load_cached_with_bloat(store: &IndexStore, root: &Path) -> Option<CachedTree> {
    let indexed = match store.load(root) {
        Ok(Some(indexed)) => indexed,
        Ok(None) => return None,
        Err(err) => {
            tracing::warn!(%err, path = %root.display(), "failed to load cached index");
            return None;
        }
    };
    if !indexed.tree.root_path.is_dir() {
        return None;
    }
    let tree = Arc::new(indexed.tree);
    let findings = detect_bloat(&tree);
    Some(CachedTree {
        tree,
        meta: indexed.meta,
        findings,
    })
}

/// Replays historical OS events since `since` and incrementally patches `tree` if needed.
pub(crate) fn run_catchup_blocking(
    tree: &ScanTree,
    since: FsEventCursor,
    ignore_prefixes: &[PathBuf],
) -> CatchupOutcome {
    match collect_fsevents_since(&tree.root_path, since) {
        FsReplayResult::Unavailable => CatchupOutcome::Unavailable,
        FsReplayResult::FullRescanRequired { reason, .. } => {
            CatchupOutcome::FullRescanRequired(reason)
        }
        FsReplayResult::Changes { dirs, cursor } => {
            if dirs.is_empty() {
                return CatchupOutcome::UpToDate(cursor);
            }
            match apply_dirty_dirs(tree, &dirs, ignore_prefixes) {
                Ok(IncrementalResult::UpToDate) => CatchupOutcome::UpToDate(cursor),
                Ok(IncrementalResult::Patched {
                    tree: patched,
                    summary,
                }) => {
                    let arc_tree = Arc::new(patched);
                    let findings = detect_bloat(&arc_tree);
                    CatchupOutcome::Patched(PatchPayload {
                        tree: arc_tree,
                        findings,
                        cursor: Some(cursor),
                        summary,
                    })
                }
                Ok(IncrementalResult::FullRescanRequired(reason)) => {
                    CatchupOutcome::FullRescanRequired(reason)
                }
                Err(err) => CatchupOutcome::FullRescanRequired(err.to_string()),
            }
        }
    }
}

/// Applies a live watcher directory batch onto `tree` and recomputes bloat findings.
pub(crate) fn run_live_patch_blocking(
    tree: &ScanTree,
    dirs: &[FsDirtyDir],
    ignore_prefixes: &[PathBuf],
) -> LivePatchOutcome {
    match apply_dirty_dirs(tree, dirs, ignore_prefixes) {
        Ok(IncrementalResult::UpToDate) => LivePatchOutcome::UpToDate,
        Ok(IncrementalResult::Patched {
            tree: patched,
            summary,
        }) => {
            let arc_tree = Arc::new(patched);
            let findings = detect_bloat(&arc_tree);
            LivePatchOutcome::Patched {
                tree: arc_tree,
                findings,
                summary,
            }
        }
        Ok(IncrementalResult::FullRescanRequired(reason)) => {
            LivePatchOutcome::FullRescanRequired(reason)
        }
        Err(err) => {
            tracing::warn!(%err, root = %tree.root_path.display(), "live incremental patch failed");
            LivePatchOutcome::Failed
        }
    }
}

/// Extracts a valid OS event cursor from persisted [`IndexMeta`], if non-zero.
#[must_use]
pub(crate) fn cursor_from_meta(meta: IndexMeta) -> Option<FsEventCursor> {
    (meta.fsevent_id > 0 && meta.stream_uuid != [0; 16]).then_some(FsEventCursor {
        event_id: meta.fsevent_id,
        stream_uuid: meta.stream_uuid,
    })
}

/// Formats a compact status pill detail string for an applied incremental patch.
#[must_use]
pub(crate) fn format_patch_detail(summary: PatchSummary) -> String {
    let plural = if summary.patched_dirs == 1 { "" } else { "s" };
    format!(
        "{} dir{plural} • {}",
        summary.patched_dirs,
        format_duration_ms(summary.duration_ms)
    )
}

/// Rebinds selected bloat checkboxes by path after tree compaction changes [`NodeId`]s.
#[must_use]
pub(crate) fn rebind_selected_bloat(
    old_findings: &[BloatFinding],
    old_selected: &HashSet<NodeId>,
    new_findings: &[BloatFinding],
) -> HashSet<NodeId> {
    if old_selected.is_empty() {
        return HashSet::new();
    }
    let selected_paths: HashSet<&Path> = old_findings
        .iter()
        .filter(|f| old_selected.contains(&f.node_id))
        .map(|f| f.path.as_path())
        .collect();
    new_findings
        .iter()
        .filter(|f| selected_paths.contains(f.path.as_path()))
        .map(|f| f.node_id)
        .collect()
}

pub(crate) fn rel_path_under(root: &Path, full: &Path) -> Option<String> {
    let rel = full.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(p) => parts.push(p.to_string_lossy()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts.join("/"))
}
