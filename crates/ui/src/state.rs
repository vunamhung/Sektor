use std::path::{Path, PathBuf};

use sektor_core::{DirDelta, FileCategory, NodeId, NodeKind, ScanRecord, VolumeInfo};

pub use crate::explorer_search::{build_direct_entries, search_subtree_entries};

/// Active top-level navigation section inside the Sektor workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveSection {
    Explorer,
    Cleanup,
    Snapshots,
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
#[derive(Debug, Clone, PartialEq)]
pub struct ScanProgress {
    pub root: PathBuf,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub expected_bytes: Option<u64>,
    /// Monotonic completion fraction in `0.0..=1.0` (`0.0..=0.99` while walking, `1.0` finalizing).
    pub progress_ratio: f32,
    pub current_path: String,
}

impl ScanProgress {
    /// Creates an initial scan progress snapshot for `root`.
    #[must_use]
    pub const fn new(root: PathBuf, expected_bytes: Option<u64>) -> Self {
        Self {
            root,
            files: 0,
            dirs: 0,
            bytes: 0,
            expected_bytes,
            progress_ratio: 0.0,
            current_path: String::new(),
        }
    }

    /// Applies one throttled progress update while keeping completion ratio monotonic.
    pub fn apply_event(
        &mut self,
        files: u64,
        dirs: u64,
        bytes: u64,
        tree_ratio: f32,
        current_path: String,
    ) {
        self.files = files;
        self.dirs = dirs;
        self.bytes = bytes;
        self.current_path = current_path;
        let tree = if tree_ratio.is_finite() {
            tree_ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let raw = match self.expected_bytes {
            Some(expected) if expected > 0 => {
                #[allow(clippy::cast_possible_truncation)]
                let byte_ratio = (bytes as f64 / expected as f64).clamp(0.0, 1.0) as f32;
                0.65 * byte_ratio + 0.35 * tree
            }
            _ => tree,
        };
        self.progress_ratio = self.progress_ratio.max(raw.min(0.99));
    }

    /// Marks traversal complete while post-scan bloat analysis finishes off-thread.
    pub fn mark_finalizing(&mut self) {
        self.progress_ratio = 1.0;
        "Finalizing analysis...".clone_into(&mut self.current_path);
    }

    /// Returns the rounded whole completion percentage in `0..=100`.
    #[must_use]
    pub fn percent(&self) -> u8 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            (self.progress_ratio.clamp(0.0, 1.0) * 100.0).round() as u8
        }
    }
}

/// Estimates expected physical bytes for `root` from mounted volume usage or prior scan history.
#[must_use]
pub fn estimate_expected_bytes(
    root: &Path,
    volumes: &[VolumeInfo],
    history: &[ScanRecord],
) -> Option<u64> {
    volumes
        .iter()
        .find(|v| v.mount_point == root)
        .map(|v| v.used_bytes)
        .or_else(|| {
            let root_str = root.to_string_lossy();
            history
                .iter()
                .find(|r| r.root_path == root_str)
                .map(|r| r.total_physical_bytes)
        })
        .filter(|&bytes| bytes > 0)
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::ScanProgress;

    #[test]
    fn test_scan_progress_is_monotonic_and_caps_until_finalizing() {
        let mut p = ScanProgress::new(PathBuf::from("/"), Some(1_000));
        assert_eq!(p.percent(), 0);

        p.apply_event(10, 2, 500, 0.5, "/Users".to_owned());
        assert_eq!(p.percent(), 50);

        // Regression or NaN input must never move progress backwards.
        p.apply_event(12, 3, 400, f32::NAN, "/Users/a".to_owned());
        assert_eq!(p.percent(), 50);

        // Exceeding expected bytes caps at 99% while traversal is active.
        p.apply_event(100, 10, 2_000, 1.0, "/Users/z".to_owned());
        assert_eq!(p.percent(), 99);

        p.mark_finalizing();
        assert_eq!(p.percent(), 100);
    }

    #[test]
    fn test_scan_progress_without_expected_bytes_uses_tree_ratio() {
        let mut p = ScanProgress::new(PathBuf::from("/tmp"), None);
        p.apply_event(5, 1, 1024, 0.42, "/tmp/sub".to_owned());
        assert_eq!(p.percent(), 42);
    }
}
