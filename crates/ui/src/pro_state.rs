use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Entity, UniformListScrollHandle};
use sektor_core::{
    ApfsSnapshotInfo, BloatFinding, BloatSafety, DuplicateGroup, LargestFileEntry, NodeId,
    NodeKind, ScanTree,
};
use sektor_infra::IndexCacheStats;

use crate::text_input::TextInput;

pub(crate) const LARGEST_MIN_BYTES: u64 = 50 * 1_000_000;
pub(crate) const LARGEST_LIMIT: usize = 200;

/// Active sub-tab inside the Smart Cleanup view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CleanupTab {
    #[default]
    Bloat,
    Largest,
    Duplicates,
}

/// Floating right-click context menu anchor state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextMenuState {
    pub node_id: NodeId,
    pub x: f32,
    pub y: f32,
}

/// Grouped state for Smart Cleanup v2, APFS Snapshots, keyboard nav, context menu, and cache.
#[allow(clippy::struct_excessive_bools)]
pub struct ProViewState {
    pub apfs_snapshots: Vec<ApfsSnapshotInfo>,
    pub deleting_snapshot: Option<String>,
    pub confirm_delete_snapshot: Option<String>,
    pub cleanup_tab: CleanupTab,
    pub cleanup_safety_filter: Option<BloatSafety>,
    pub cleanup_query: String,
    pub cleanup_search_input: Entity<TextInput>,
    pub largest_files: Vec<LargestFileEntry>,
    pub duplicates: Vec<DuplicateGroup>,
    pub dupes_scanning: bool,
    pub dupes_scanned: bool,
    pub dupes_cancel: Option<Arc<AtomicBool>>,
    pub dupes_seq: u64,
    pub root_seq: u64,
    pub selected_list_idx: Option<usize>,
    pub explorer_scroll: UniformListScrollHandle,
    pub context_menu: Option<ContextMenuState>,
    pub confirm_permanent_delete: bool,
    pub emptying_trash: bool,
    pub index_cache_stats: IndexCacheStats,
}

impl ProViewState {
    /// Initializes grouped Pro UI state with the provided Cleanup search input entity.
    #[must_use]
    pub fn new(cleanup_search_input: Entity<TextInput>) -> Self {
        Self {
            apfs_snapshots: Vec::new(),
            deleting_snapshot: None,
            confirm_delete_snapshot: None,
            cleanup_tab: CleanupTab::Bloat,
            cleanup_safety_filter: None,
            cleanup_query: String::new(),
            cleanup_search_input,
            largest_files: Vec::new(),
            duplicates: Vec::new(),
            dupes_scanning: false,
            dupes_scanned: false,
            dupes_cancel: None,
            dupes_seq: 0,
            root_seq: 0,
            selected_list_idx: None,
            explorer_scroll: UniformListScrollHandle::new(),
            context_menu: None,
            confirm_permanent_delete: false,
            emptying_trash: false,
            index_cache_stats: IndexCacheStats::default(),
        }
    }

    /// Cancels any in-flight duplicate scan and clears previous duplicate results.
    pub fn cancel_and_reset_duplicates(&mut self) {
        reset_duplicate_fields(
            &mut self.duplicates,
            &mut self.dupes_scanning,
            &mut self.dupes_scanned,
            &mut self.dupes_cancel,
            &mut self.dupes_seq,
        );
    }

    /// Bumps the root generation, cancels duplicate scans, and clears transient menus/confirmations.
    pub fn reset_for_root_switch(&mut self) {
        self.root_seq = self.root_seq.wrapping_add(1);
        self.cancel_and_reset_duplicates();
        self.context_menu = None;
        self.confirm_permanent_delete = false;
    }

    /// Resets per-tree Pro state when a new scan finishes or a cached root hydrates.
    pub fn reset_for_new_tree(&mut self, largest_files: Vec<LargestFileEntry>) {
        self.reset_for_root_switch();
        self.largest_files = largest_files;
        self.selected_list_idx = None;
    }
}

pub(crate) fn reset_duplicate_fields(
    dupes: &mut Vec<DuplicateGroup>,
    scanning: &mut bool,
    scanned: &mut bool,
    cancel: &mut Option<Arc<AtomicBool>>,
    seq: &mut u64,
) {
    if let Some(flag) = cancel.take() {
        flag.store(true, Ordering::Release);
    }
    *seq = seq.wrapping_add(1);
    (*scanning, *scanned) = (false, false);
    dupes.clear();
}

/// Returns indices into `findings` matching `safety` and case-insensitive `query`.
#[must_use]
pub fn filter_bloat_indices(
    findings: &[BloatFinding],
    safety: Option<BloatSafety>,
    query: &str,
) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    let hit = |s: &str| s.to_ascii_lowercase().contains(&q);
    (0..findings.len())
        .filter(|&i| {
            let f = &findings[i];
            safety.is_none_or(|t| f.safety == t)
                && (q.is_empty()
                    || hit(&f.rule_name)
                    || hit(&f.relative_path)
                    || hit(f.category.label()))
        })
        .collect()
}

/// Moves a list selection index by `delta` (`-1` up, `+1` down), clamping cleanly within `0..len`.
#[must_use]
pub fn move_selection(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match current {
        None if delta >= 0 => 0,
        None => last,
        Some(idx) => idx.saturating_add_signed(delta).min(last),
    })
}

/// Rebinds duplicate groups onto `tree` by relative path, dropping stale, modified, or singleton entries.
pub fn rebind_duplicate_groups(tree: &ScanTree, groups: &mut Vec<DuplicateGroup>) {
    groups.retain_mut(|group| {
        let size = group.size_bytes;
        group.files.retain_mut(|file| {
            let Some(new_id) = tree.find_rel_path(&file.relative_path) else {
                return false;
            };
            let Some(node) = tree.node(new_id) else {
                return false;
            };
            if node.deleted
                || node.kind != NodeKind::File
                || node.logical_size != size
                || node.modified_epoch != file.modified_epoch
            {
                return false;
            }
            file.node_id = new_id;
            true
        });
        if group.files.len() < 2 {
            return false;
        }
        let extra = u64::try_from(group.files.len().saturating_sub(1)).unwrap_or(u64::MAX);
        group.reclaimable_bytes = size.saturating_mul(extra);
        true
    });
}

#[cfg(test)]
#[path = "pro_state_tests.rs"]
mod tests;
