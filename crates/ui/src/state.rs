use std::path::PathBuf;

use sektor_core::{DirDelta, FileCategory, NodeId, NodeKind, ScanRecord};

pub use crate::explorer_search::{build_direct_entries, search_subtree_entries};

/// Active top-level navigation section inside the Sektor workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveSection {
    Explorer,
    Cleanup,
    Timeline,
    Settings,
}

/// Active visualization layout inside the Explorer view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorerMode {
    Sunburst,
    Treemap,
    List,
}

/// A filesystem item staged in the bottom Collector bar for safe trashing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectorItem {
    pub node_id: NodeId,
    pub path: PathBuf,
    pub label: String,
    pub physical_size: u64,
}

/// One row displayed in the virtualized Explorer list (direct child or search hit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    pub node_id: NodeId,
    pub name: String,
    pub subtitle: Option<String>,
    pub physical_size: u64,
    pub share_parent: u64,
    pub kind: NodeKind,
    pub category: FileCategory,
    pub permission_denied: bool,
}

/// Live progress snapshot streamed from an active background scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanProgress {
    pub root: PathBuf,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub current_path: String,
}

/// Cached `SQLite` scan history and latest root growth diff for the Timeline view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineState {
    pub history: Vec<ScanRecord>,
    pub prev_scan: Option<ScanRecord>,
    pub curr_scan: Option<ScanRecord>,
    pub deltas: Vec<DirDelta>,
}

/// Formats a millisecond scan duration as a compact human-readable string.
#[must_use]
pub fn format_duration_ms(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.2} s", ms as f64 / 1_000.0)
    } else {
        let secs = ms / 1_000;
        format!("{}m {}s", secs / 60, secs % 60)
    }
}
