use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::tree::DirSnapshot;

/// Metadata row for one persisted scan in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanRecord {
    pub id: i64,
    pub root_path: String,
    pub scanned_at: i64,
    pub total_physical_bytes: u64,
    pub total_logical_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub volume_total_bytes: Option<u64>,
    pub volume_free_bytes: Option<u64>,
    pub duration_ms: u64,
}

/// Size change of a single directory between two historical scans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirDelta {
    pub rel_path: String,
    pub prev_bytes: u64,
    pub curr_bytes: u64,
    pub delta_bytes: i64,
}

/// Computes directory size deltas between `prev` and `curr`, sorted by largest growth first.
#[must_use]
pub fn compute_dir_deltas(prev: &[DirSnapshot], curr: &[DirSnapshot]) -> Vec<DirDelta> {
    let mut prev_map: HashMap<&str, u64> = HashMap::with_capacity(prev.len());
    for snap in prev {
        prev_map.insert(snap.rel_path.as_str(), snap.physical_size);
    }

    let mut deltas = Vec::new();
    let mut seen: HashSet<&str> = HashSet::with_capacity(curr.len());

    for snap in curr {
        seen.insert(snap.rel_path.as_str());
        let prev_bytes = prev_map.get(snap.rel_path.as_str()).copied().unwrap_or(0);
        let delta_bytes = saturating_signed_diff(snap.physical_size, prev_bytes);
        if delta_bytes != 0 {
            deltas.push(DirDelta {
                rel_path: snap.rel_path.clone(),
                prev_bytes,
                curr_bytes: snap.physical_size,
                delta_bytes,
            });
        }
    }

    for snap in prev {
        if !seen.contains(snap.rel_path.as_str()) && snap.physical_size > 0 {
            let delta_bytes = saturating_signed_diff(0, snap.physical_size);
            deltas.push(DirDelta {
                rel_path: snap.rel_path.clone(),
                prev_bytes: snap.physical_size,
                curr_bytes: 0,
                delta_bytes,
            });
        }
    }

    deltas.sort_by_key(|a| std::cmp::Reverse(a.delta_bytes));
    deltas
}

/// Computes a saturating signed byte difference `curr - prev`.
#[must_use]
pub fn saturating_signed_diff(curr: u64, prev: u64) -> i64 {
    if curr >= prev {
        i64::try_from(curr - prev).unwrap_or(i64::MAX)
    } else {
        let mag = i64::try_from(prev - curr).unwrap_or(i64::MAX);
        mag.saturating_neg()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_dir_deltas_growth_and_removal() {
        let prev = vec![
            DirSnapshot {
                rel_path: "Library/Caches".to_owned(),
                physical_size: 1_000,
                file_count: 10,
            },
            DirSnapshot {
                rel_path: "OldBuild".to_owned(),
                physical_size: 500,
                file_count: 5,
            },
        ];
        let curr = vec![
            DirSnapshot {
                rel_path: "Library/Caches".to_owned(),
                physical_size: 3_500,
                file_count: 25,
            },
            DirSnapshot {
                rel_path: ".ollama/models".to_owned(),
                physical_size: 4_000,
                file_count: 2,
            },
        ];
        let deltas = compute_dir_deltas(&prev, &curr);
        assert_eq!(deltas.len(), 3);
        assert_eq!(deltas[0].rel_path, ".ollama/models");
        assert_eq!(deltas[0].delta_bytes, 4_000);
        assert_eq!(deltas[1].rel_path, "Library/Caches");
        assert_eq!(deltas[1].delta_bytes, 2_500);
        assert_eq!(deltas[2].rel_path, "OldBuild");
        assert_eq!(deltas[2].delta_bytes, -500);
    }

    #[test]
    fn test_saturating_signed_diff_extremes() {
        assert_eq!(saturating_signed_diff(100, 40), 60);
        assert_eq!(saturating_signed_diff(40, 100), -60);
        assert_eq!(saturating_signed_diff(u64::MAX, 0), i64::MAX);
        assert_eq!(saturating_signed_diff(0, u64::MAX), -i64::MAX);
    }
}
