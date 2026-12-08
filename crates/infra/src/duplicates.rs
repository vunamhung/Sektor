use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use sektor_core::{DuplicateFile, DuplicateGroup, NodeId, NodeKind, ScanTree};

use crate::duplicates_io::{
    Digest128, FULL_CHUNK_LEN, SAMPLE_LEN, files_equal, full_digest, sample_digest,
};

/// Finds content-identical duplicate files in `tree` via a 2-phase hash pipeline
/// followed by exact byte-for-byte verification against each group leader.
///
/// Excludes deleted nodes, cloud-only dataless stubs, already-deduplicated hardlinks
/// (`physical_size == 0`), and files smaller than `min_bytes`.
#[must_use]
pub fn find_duplicate_files(
    tree: &ScanTree,
    min_bytes: u64,
    limit: usize,
    cancel: &AtomicBool,
) -> Vec<DuplicateGroup> {
    if limit == 0 || tree.nodes.is_empty() || cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }

    let size_buckets = collect_size_buckets(tree, min_bytes);
    let mut sample_buf = vec![0u8; SAMPLE_LEN];
    let mut full_buf = vec![0u8; FULL_CHUNK_LEN];
    let mut cmp_buf_a = vec![0u8; FULL_CHUNK_LEN];
    let mut cmp_buf_b = vec![0u8; FULL_CHUNK_LEN];
    let mut groups = Vec::new();
    let mut top_keys: BinaryHeap<Reverse<(u64, u64)>> = BinaryHeap::new();

    'outer: for (size_bytes, node_ids) in size_buckets {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let bucket_cap = (max_reclaimable(size_bytes, node_ids.len()), size_bytes);
        if top_keys.len() >= limit
            && top_keys
                .peek()
                .is_some_and(|Reverse(threshold)| *threshold >= bucket_cap)
        {
            break;
        }
        let sample_buckets = group_by_sample(tree, size_bytes, &node_ids, &mut sample_buf, cancel);
        for sample_group in sample_buckets {
            if cancel.load(Ordering::Relaxed) {
                break 'outer;
            }
            let full_buckets =
                group_by_full_digest(size_bytes, &sample_group, &mut full_buf, cancel);
            for candidates in full_buckets {
                if cancel.load(Ordering::Relaxed) {
                    break 'outer;
                }
                let verified = partition_exact_matches(
                    size_bytes,
                    candidates,
                    &mut cmp_buf_a,
                    &mut cmp_buf_b,
                    cancel,
                );
                if cancel.load(Ordering::Relaxed) {
                    break 'outer;
                }
                for matched_ids in verified {
                    let group = build_group(tree, size_bytes, matched_ids);
                    let key = (group.reclaimable_bytes, group.size_bytes);
                    if top_keys.len() < limit {
                        top_keys.push(Reverse(key));
                    } else if top_keys
                        .peek()
                        .is_some_and(|Reverse(min_top)| key > *min_top)
                    {
                        let _ = top_keys.pop();
                        top_keys.push(Reverse(key));
                    }
                    groups.push(group);
                }
            }
        }
    }

    groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| first_rel_path(a).cmp(first_rel_path(b)))
    });
    groups.truncate(limit);
    groups
}

fn collect_size_buckets(tree: &ScanTree, min_bytes: u64) -> Vec<(u64, Vec<NodeId>)> {
    let mut by_size: HashMap<u64, Vec<NodeId>> = HashMap::new();
    for (idx, node) in tree.nodes.iter().enumerate() {
        if node.deleted
            || node.kind != NodeKind::File
            || node.cloud_dataless
            || node.physical_size == 0
            || node.logical_size < min_bytes
        {
            continue;
        }
        let Ok(raw_id) = u32::try_from(idx) else {
            break;
        };
        by_size
            .entry(node.logical_size)
            .or_default()
            .push(NodeId(raw_id));
    }
    let mut buckets: Vec<(u64, Vec<NodeId>)> = by_size
        .into_iter()
        .filter(|(_, ids)| ids.len() >= 2)
        .collect();
    buckets.sort_by(|(size_a, ids_a), (size_b, ids_b)| {
        max_reclaimable(*size_b, ids_b.len())
            .cmp(&max_reclaimable(*size_a, ids_a.len()))
            .then_with(|| size_b.cmp(size_a))
    });
    buckets
}

fn max_reclaimable(size_bytes: u64, count: usize) -> u64 {
    let extra = u64::try_from(count.saturating_sub(1)).unwrap_or(u64::MAX);
    size_bytes.saturating_mul(extra)
}

fn group_by_sample(
    tree: &ScanTree,
    size_bytes: u64,
    node_ids: &[NodeId],
    buf: &mut [u8],
    cancel: &AtomicBool,
) -> Vec<Vec<(NodeId, PathBuf)>> {
    let mut by_sample: HashMap<Digest128, Vec<(NodeId, PathBuf)>> = HashMap::new();
    let mut seen_inodes = HashSet::new();
    for &node_id in node_ids {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let path = tree.full_path(node_id);
        let Some((digest, file_id)) = sample_digest(&path, size_bytes, buf) else {
            continue;
        };
        if let Some(id) = file_id
            && !seen_inodes.insert(id)
        {
            continue;
        }
        by_sample.entry(digest).or_default().push((node_id, path));
    }
    by_sample.into_values().filter(|g| g.len() >= 2).collect()
}

fn group_by_full_digest(
    size_bytes: u64,
    candidates: &[(NodeId, PathBuf)],
    buf: &mut [u8],
    cancel: &AtomicBool,
) -> Vec<Vec<(NodeId, PathBuf)>> {
    let mut by_full: HashMap<Digest128, Vec<(NodeId, PathBuf)>> = HashMap::new();
    for (node_id, path) in candidates {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let Some(digest) = full_digest(path, size_bytes, buf, cancel) else {
            continue;
        };
        by_full
            .entry(digest)
            .or_default()
            .push((*node_id, path.clone()));
    }
    by_full.into_values().filter(|g| g.len() >= 2).collect()
}

fn partition_exact_matches(
    size_bytes: u64,
    candidates: Vec<(NodeId, PathBuf)>,
    buf_a: &mut [u8],
    buf_b: &mut [u8],
    cancel: &AtomicBool,
) -> Vec<Vec<NodeId>> {
    let mut classes: Vec<(PathBuf, Vec<NodeId>)> = Vec::new();
    for (node_id, path) in candidates {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let mut matched = false;
        for (leader_path, ids) in &mut classes {
            if files_equal(leader_path, &path, size_bytes, buf_a, buf_b, cancel) {
                ids.push(node_id);
                matched = true;
                break;
            }
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
        }
        if !matched {
            classes.push((path, vec![node_id]));
        }
    }
    classes
        .into_iter()
        .map(|(_, ids)| ids)
        .filter(|ids| ids.len() >= 2)
        .collect()
}

fn build_group(tree: &ScanTree, size_bytes: u64, node_ids: Vec<NodeId>) -> DuplicateGroup {
    let mut files: Vec<DuplicateFile> = node_ids
        .into_iter()
        .filter_map(|node_id| {
            let node = tree.node(node_id)?;
            Some(DuplicateFile {
                node_id,
                relative_path: tree.relative_path(node_id),
                modified_epoch: node.modified_epoch,
            })
        })
        .collect();
    files.sort_by(|a, b| {
        b.modified_epoch
            .cmp(&a.modified_epoch)
            .then_with(|| a.relative_path.cmp(&b.relative_path))
    });
    let extra_copies = u64::try_from(files.len().saturating_sub(1)).unwrap_or(u64::MAX);
    DuplicateGroup {
        size_bytes,
        reclaimable_bytes: size_bytes.saturating_mul(extra_copies),
        files,
    }
}

fn first_rel_path(group: &DuplicateGroup) -> &str {
    group.files.first().map_or("", |f| f.relative_path.as_str())
}

#[cfg(test)]
#[path = "duplicates_tests.rs"]
mod tests;
