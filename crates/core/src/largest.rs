use std::cmp::Reverse;
use std::collections::BinaryHeap;

use serde::{Deserialize, Serialize};

use crate::category::FileCategory;
use crate::tree::{NodeId, NodeKind, ScanTree};

/// One ranked file returned by [`find_largest_files`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LargestFileEntry {
    pub node_id: NodeId,
    pub name: String,
    pub relative_path: String,
    pub physical_size: u64,
    pub logical_size: u64,
    pub modified_epoch: i64,
    pub category: FileCategory,
}

/// One file member belonging to a content-identical [`DuplicateGroup`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateFile {
    pub node_id: NodeId,
    pub relative_path: String,
    pub modified_epoch: i64,
}

/// Group of two or more identical files sharing the same byte size and content hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub size_bytes: u64,
    pub reclaimable_bytes: u64,
    pub files: Vec<DuplicateFile>,
}

/// Finds up to `limit` largest non-deleted, locally-resident files with `physical_size >= min_bytes`.
///
/// Uses a bounded min-heap and computes `relative_path` only for the final top `limit` entries.
#[must_use]
pub fn find_largest_files(tree: &ScanTree, min_bytes: u64, limit: usize) -> Vec<LargestFileEntry> {
    if limit == 0 || tree.nodes.is_empty() {
        return Vec::new();
    }

    let mut heap: BinaryHeap<Reverse<(u64, Reverse<u32>)>> =
        BinaryHeap::with_capacity(limit.min(tree.nodes.len()));

    for (idx, node) in tree.nodes.iter().enumerate() {
        if node.deleted
            || node.kind != NodeKind::File
            || node.cloud_dataless
            || node.physical_size < min_bytes
        {
            continue;
        }
        let Ok(raw_id) = u32::try_from(idx) else {
            break;
        };
        let candidate = (node.physical_size, Reverse(raw_id));
        if heap.len() < limit {
            heap.push(Reverse(candidate));
        } else if let Some(&Reverse(worst)) = heap.peek()
            && candidate > worst
        {
            heap.pop();
            heap.push(Reverse(candidate));
        }
    }

    heap.into_sorted_vec()
        .into_iter()
        .filter_map(|Reverse((_, Reverse(raw_id)))| {
            let id = NodeId(raw_id);
            let node = tree.node(id)?;
            Some(LargestFileEntry {
                node_id: id,
                name: tree.name(id).to_owned(),
                relative_path: tree.relative_path(id),
                physical_size: node.physical_size,
                logical_size: node.logical_size,
                modified_epoch: node.modified_epoch,
                category: node.category,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::tree::ScanStats;
    use crate::tree_pack::{RawTreeNode, pack_tree};

    fn raw_file(name: &str, phys: u64, logi: u64, dataless: bool) -> RawTreeNode {
        RawTreeNode {
            name: name.to_owned(),
            kind: NodeKind::File,
            physical_size: phys,
            logical_size: logi,
            modified_epoch: 1_700_000_000,
            permission_denied: false,
            cloud_dataless: dataless,
            children: Vec::new(),
        }
    }

    fn raw_dir(name: &str, children: Vec<RawTreeNode>) -> RawTreeNode {
        RawTreeNode {
            name: name.to_owned(),
            kind: NodeKind::Directory,
            physical_size: 0,
            logical_size: 0,
            modified_epoch: 0,
            permission_denied: false,
            cloud_dataless: false,
            children,
        }
    }

    #[test]
    fn test_find_largest_files_sorts_filters_skips_deleted_and_dataless_and_truncates() {
        let root = raw_dir(
            "root",
            vec![
                raw_dir(
                    "media",
                    vec![
                        raw_file("giant_cloud.mov", 50_000, 50_000, true),
                        raw_file("deleted.mp4", 40_000, 40_000, false),
                        raw_file("movie.mp4", 30_000, 28_000, false),
                        raw_file("clip.mkv", 20_000, 20_000, false),
                    ],
                ),
                raw_file("archive.zip", 10_000, 10_000, false),
                raw_file("backup.tar", 20_000, 20_000, false),
                raw_file("tiny.txt", 500, 500, false),
            ],
        );
        let mut tree = pack_tree(PathBuf::from("/tmp/root"), root, ScanStats::default());
        let deleted_id = tree.find_rel_path("media/deleted.mp4").expect("deleted");
        tree.mark_deleted(deleted_id);

        let top2 = find_largest_files(&tree, 1_000, 2);
        assert_eq!(top2.len(), 2);
        assert_eq!(top2[0].name, "movie.mp4");
        assert_eq!(top2[0].relative_path, "media/movie.mp4");
        assert_eq!(top2[0].physical_size, 30_000);
        assert_eq!(top2[0].logical_size, 28_000);
        assert_eq!(top2[0].category, FileCategory::Media);
        assert_eq!(top2[1].name, "backup.tar");
        assert_eq!(top2[1].physical_size, 20_000);

        let all_above_1k = find_largest_files(&tree, 1_000, 10);
        let names: Vec<_> = all_above_1k.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["movie.mp4", "backup.tar", "clip.mkv", "archive.zip"]
        );

        assert_eq!(find_largest_files(&tree, 1_000, 0), Vec::new());
        assert_eq!(find_largest_files(&tree, 100_000, 10), Vec::new());
    }
}
