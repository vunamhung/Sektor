use std::cmp::Reverse;
use std::sync::atomic::{AtomicU64, Ordering};

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use sektor_core::{NodeId, NodeKind, ScanTree};

use crate::state::ListEntry;

/// Builds direct non-deleted child rows for `focused`, sorted largest-first.
#[must_use]
pub fn build_direct_entries(tree: &ScanTree, focused: NodeId) -> Vec<ListEntry> {
    let share_parent = tree.node(focused).map_or(0, |n| n.physical_size);
    let mut entries: Vec<ListEntry> = tree
        .child_ids(focused)
        .filter_map(|cid| {
            let node = tree.node(cid)?;
            if node.deleted {
                return None;
            }
            Some(ListEntry {
                node_id: cid,
                name: tree.name(cid).to_owned(),
                subtitle: None,
                physical_size: node.physical_size,
                share_parent,
                kind: node.kind,
                category: node.category,
                permission_denied: node.permission_denied,
            })
        })
        .collect();
    entries.sort_by_key(|e| Reverse(e.physical_size));
    entries
}

/// Walks the `focused` subtree and fuzzy-matches entries with `nucleo_matcher`.
///
/// Periodically polls `cancel` against `expected_seq` (every 1024 visited nodes) and returns
/// `None` immediately when superseded. Constructs relative subtitles only for the winning
/// `<= limit` entries. Safe to invoke on a background worker thread.
#[must_use]
pub fn search_subtree_entries(
    tree: &ScanTree,
    focused: NodeId,
    query: &str,
    limit: usize,
    cancel: &AtomicU64,
    expected_seq: u64,
) -> Option<Vec<ListEntry>> {
    if cancel.load(Ordering::Relaxed) != expected_seq {
        return None;
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Some(build_direct_entries(tree, focused));
    }
    if limit == 0 {
        return Some(Vec::new());
    }

    let share_parent = tree.node(focused).map_or(0, |n| n.physical_size);
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(trimmed, CaseMatching::Smart, Normalization::Smart);
    let match_path = trimmed.contains('/');
    let mut utf32_buf = Vec::new();
    let mut chain = Vec::new();
    let mut path_buf = String::new();
    let mut scored: Vec<(u32, u64, NodeId)> = Vec::new();
    let mut stack = vec![focused];
    let mut visited = 0u32;

    while let Some(dir_id) = stack.pop() {
        for cid in tree.child_ids(dir_id) {
            visited = visited.wrapping_add(1);
            if visited.trailing_zeros() >= 10 && cancel.load(Ordering::Relaxed) != expected_seq {
                return None;
            }
            let Some(node) = tree.node(cid) else {
                continue;
            };
            if node.deleted {
                continue;
            }
            let score = if match_path {
                write_relative_path(tree, focused, cid, &mut chain, &mut path_buf);
                pattern.score(Utf32Str::new(&path_buf, &mut utf32_buf), &mut matcher)
            } else {
                pattern.score(Utf32Str::new(tree.name(cid), &mut utf32_buf), &mut matcher)
            };
            if let Some(best) = score {
                scored.push((best, node.physical_size, cid));
            }
            if node.kind == NodeKind::Directory && node.children_len > 0 {
                stack.push(cid);
            }
        }
    }

    if cancel.load(Ordering::Relaxed) != expected_seq {
        return None;
    }
    if scored.len() > limit {
        scored.select_nth_unstable_by_key(limit, |&(score, size, cid)| {
            (Reverse(score), Reverse(size), cid)
        });
        scored.truncate(limit);
    }
    scored.sort_by_key(|&(score, size, cid)| (Reverse(score), Reverse(size), cid));

    let entries = scored
        .into_iter()
        .filter_map(|(_, _, cid)| {
            let node = tree.node(cid)?;
            write_relative_path(tree, focused, cid, &mut chain, &mut path_buf);
            Some(ListEntry {
                node_id: cid,
                name: tree.name(cid).to_owned(),
                subtitle: Some(path_buf.clone()),
                physical_size: node.physical_size,
                share_parent,
                kind: node.kind,
                category: node.category,
                permission_denied: node.permission_denied,
            })
        })
        .collect();
    Some(entries)
}

fn write_relative_path(
    tree: &ScanTree,
    focused: NodeId,
    mut id: NodeId,
    chain: &mut Vec<NodeId>,
    out: &mut String,
) {
    chain.clear();
    out.clear();
    while id != focused {
        chain.push(id);
        let Some(parent) = tree.node(id).and_then(|n| n.parent) else {
            break;
        };
        id = parent;
    }
    for &nid in chain.iter().rev() {
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(tree.name(nid));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sektor_core::{RawTreeNode, ScanStats, pack_tree};

    use super::*;

    fn raw(name: &str, kind: NodeKind, size: u64, children: Vec<RawTreeNode>) -> RawTreeNode {
        RawTreeNode {
            name: name.to_owned(),
            kind,
            physical_size: size,
            logical_size: size,
            modified_epoch: 0,
            permission_denied: false,
            cloud_dataless: false,
            children,
        }
    }

    #[test]
    fn test_direct_and_subtree_search_respects_ranking_deleted_and_cancel() {
        let root = raw(
            "work",
            NodeKind::Directory,
            0,
            vec![
                raw(
                    "src",
                    NodeKind::Directory,
                    0,
                    vec![
                        raw("main.rs", NodeKind::File, 500, vec![]),
                        raw("helper.rs", NodeKind::File, 1_500, vec![]),
                    ],
                ),
                raw("README.md", NodeKind::File, 200, vec![]),
            ],
        );
        let mut tree = pack_tree(PathBuf::from("/work"), root, ScanStats::default());
        let direct = build_direct_entries(&tree, tree.root_id());
        assert_eq!(direct.len(), 2);
        assert_eq!(direct[0].name, "src");

        let seq = AtomicU64::new(1);
        let hits =
            search_subtree_entries(&tree, tree.root_id(), "main", 10, &seq, 1).expect("results");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "main.rs");
        assert_eq!(hits[0].subtitle.as_deref(), Some("src/main.rs"));

        let path_hits = search_subtree_entries(&tree, tree.root_id(), "src/main", 10, &seq, 1)
            .expect("path results");
        assert_eq!(path_hits.len(), 1);
        assert_eq!(path_hits[0].node_id, hits[0].node_id);

        assert!(search_subtree_entries(&tree, tree.root_id(), "main", 10, &seq, 2).is_none());

        tree.mark_deleted(hits[0].node_id);
        assert_eq!(
            search_subtree_entries(&tree, tree.root_id(), "main.rs", 10, &seq, 1),
            Some(Vec::new())
        );
    }
}
