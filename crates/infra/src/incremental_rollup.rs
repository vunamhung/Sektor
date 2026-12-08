use std::collections::HashMap;
use std::path::{Path, PathBuf};

const ROLLUP_TRIGGER_DIRS: usize = 256;
const ROLLUP_MIN_CHILDREN: usize = 8;

/// Collapses deep bursts of dirty directories (depth >= 2) into recursive ancestor patches
/// so busy subtrees like `Library/Caches` or `target/` never force a full-volume rescan.
pub(crate) fn rollup_busy_subtrees(
    root: &Path,
    merged: &mut HashMap<String, (PathBuf, bool)>,
    max_dirs: usize,
) {
    if merged.len() <= ROLLUP_TRIGGER_DIRS {
        return;
    }
    for target_depth in (2..=6).rev() {
        if merged.len() <= ROLLUP_TRIGGER_DIRS.min(max_dirs) {
            break;
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        for rel in merged.keys() {
            if let Some(anc) = ancestor_at_depth(rel, target_depth) {
                *counts.entry(anc.to_owned()).or_insert(0) += 1;
            }
        }
        let promoted: Vec<String> = counts
            .into_iter()
            .filter_map(|(anc, count)| (count >= ROLLUP_MIN_CHILDREN).then_some(anc))
            .collect();
        if promoted.is_empty() {
            continue;
        }
        for anc in promoted {
            let prefix = format!("{anc}/");
            merged.retain(|rel, _| rel == &anc || !rel.starts_with(&prefix));
            let abs = join_rel(root, &anc);
            merged
                .entry(anc)
                .and_modify(|(_, rec)| *rec = true)
                .or_insert((abs, true));
        }
    }
}

fn ancestor_at_depth(rel: &str, depth: usize) -> Option<&str> {
    let mut slashes = 0usize;
    for (idx, byte) in rel.bytes().enumerate() {
        if byte == b'/' {
            slashes += 1;
            if slashes == depth {
                return Some(&rel[..idx]);
            }
        }
    }
    None
}

fn join_rel(root: &Path, rel: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for part in rel.split('/').filter(|s| !s.is_empty()) {
        path.push(part);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rollup_collapses_deep_cache_bursts_without_touching_root() {
        let root = Path::new("/Users/alice");
        let mut merged = HashMap::new();
        for i in 0..300 {
            let rel = format!("Library/Caches/Chrome/bucket_{i}");
            let abs = join_rel(root, &rel);
            merged.insert(rel, (abs, false));
        }
        merged.insert(
            "Documents".to_owned(),
            (PathBuf::from("/Users/alice/Documents"), false),
        );

        rollup_busy_subtrees(root, &mut merged, 2048);

        assert!(merged.len() <= 5);
        assert!(merged.get("Library/Caches/Chrome").is_some_and(|(_, r)| *r));
        assert!(merged.get("Documents").is_some_and(|(_, r)| !*r));
        assert!(!merged.contains_key(""));
    }
}
