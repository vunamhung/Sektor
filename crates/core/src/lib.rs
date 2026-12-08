//! Pure domain models, arena tree, bloat rules, snapshot diff, and layout geometry.

pub mod bloat;
mod bloat_rules;
pub mod category;
pub mod diff;
pub mod error;
pub mod format;
pub mod settings;
pub mod sunburst;
pub mod time;
pub mod tree;
pub mod tree_pack;
pub mod treemap;
pub mod volume;

#[cfg(test)]
mod tree_tests;

pub use bloat::{BloatCategory, BloatFinding, BloatSafety, detect_bloat};
pub use category::{FileCategory, classify_dir, classify_file};
pub use diff::{DirDelta, ScanRecord, compute_dir_deltas, saturating_signed_diff};
pub use error::CoreError;
pub use format::{format_bytes, format_count, format_percent, format_signed_delta};
pub use settings::{AppConfig, SizeUnit, ThemePreference, WindowGeometry};
pub use sunburst::{SunburstArc, compute_sunburst, hit_test_sunburst};
pub use time::format_unix_timestamp;
pub use tree::{DirSnapshot, FileNode, NodeId, NodeKind, ScanStats, ScanTree};
pub use tree_pack::{RawTreeNode, pack_tree};
pub use treemap::{TreemapRect, compute_treemap, hit_test_treemap};
pub use volume::{ApfsSnapshotInfo, FullDiskAccessStatus, VolumeInfo};
