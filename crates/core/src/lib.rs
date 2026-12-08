//! Pure domain models, arena tree, bloat rules, snapshot diff, and layout geometry.

pub mod bloat;
mod bloat_rules;
pub mod category;
pub mod diff;
pub mod error;
pub mod format;
pub mod largest;
pub mod settings;
pub mod sunburst;
pub mod time;
pub mod tree;
pub mod tree_index;
mod tree_index_wire;
pub mod tree_pack;
pub mod tree_patch;
mod tree_patch_emit;
pub mod treemap;
pub mod volume;

#[cfg(test)]
mod bloat_tests;
#[cfg(test)]
mod tree_index_tests;
#[cfg(test)]
mod tree_patch_tests;
#[cfg(test)]
mod tree_tests;

pub use bloat::{BloatCategory, BloatFinding, BloatSafety, detect_bloat};
pub use category::{FileCategory, classify_dir, classify_file};
pub use diff::{DirDelta, ScanRecord, compute_dir_deltas, saturating_signed_diff};
pub use error::CoreError;
pub use format::{format_bytes, format_count, format_percent, format_signed_delta};
pub use largest::{DuplicateFile, DuplicateGroup, LargestFileEntry, find_largest_files};
pub use settings::{AppConfig, SizeUnit, ThemePreference, WindowGeometry};
pub use sunburst::{SunburstArc, compute_sunburst, hit_test_sunburst};
pub use time::format_unix_timestamp;
pub use tree::{DirSnapshot, FileNode, NodeId, NodeKind, ScanStats, ScanTree};
pub use tree_index::{IndexMeta, IndexedTree, decode_index, encode_index, encode_index_parts};
pub use tree_pack::{RawTreeNode, pack_tree};
pub use tree_patch::{DirPatch, patch_tree};
pub use treemap::{TreemapRect, compute_treemap, hit_test_treemap};
pub use volume::{
    ApfsSnapshotInfo, FullDiskAccessStatus, HiddenSpaceBreakdown, VolumeInfo,
    parse_tm_local_snapshot_date,
};
