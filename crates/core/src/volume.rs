use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::tree::ScanStats;

/// Mounted filesystem volume summary displayed in the sidebar and CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeInfo {
    pub name: String,
    pub mount_point: PathBuf,
    pub fs_type: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub purgeable_bytes: Option<u64>,
    pub is_internal: bool,
    pub is_read_only: bool,
}

impl VolumeInfo {
    /// Returns fraction of volume currently used in `[0.0, 1.0]`.
    #[must_use]
    pub fn used_ratio(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.used_bytes as f32 / self.total_bytes as f32).clamp(0.0, 1.0)
    }
}

/// APFS local snapshot metadata (macOS only; empty on other platforms).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApfsSnapshotInfo {
    pub name: String,
    pub volume_path: PathBuf,
    pub is_time_machine: bool,
}

const TM_SNAPSHOT_PREFIX: &str = "com.apple.TimeMachine.";
const TM_SNAPSHOT_SUFFIX: &str = ".local";

impl ApfsSnapshotInfo {
    /// Extracts the `YYYY-MM-DD-HHMMSS` timestamp from a local Time Machine snapshot name.
    #[must_use]
    pub fn time_machine_date(&self) -> Option<&str> {
        if !self.name.starts_with(TM_SNAPSHOT_PREFIX) {
            return None;
        }
        parse_tm_local_snapshot_date(&self.name)
    }

    /// Formats a friendly Time Machine label when parseable, falling back to raw snapshot name.
    #[must_use]
    pub fn display_label(&self) -> String {
        let Some(date) = self.time_machine_date() else {
            return self.name.clone();
        };
        format!(
            "Time Machine · {} {}:{}:{}",
            &date[..10],
            &date[11..13],
            &date[13..15],
            &date[15..17]
        )
    }
}

/// Parses a `YYYY-MM-DD-HHMMSS` timestamp from either a raw date string or a full
/// `com.apple.TimeMachine.<YYYY-MM-DD-HHMMSS>.local` snapshot name.
#[must_use]
pub fn parse_tm_local_snapshot_date(raw: &str) -> Option<&str> {
    let candidate = if let Some(rest) = raw.strip_prefix(TM_SNAPSHOT_PREFIX) {
        rest.strip_suffix(TM_SNAPSHOT_SUFFIX)?
    } else {
        raw
    };
    is_tm_timestamp(candidate).then_some(candidate)
}

fn is_tm_timestamp(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 17 {
        return false;
    }
    bytes.iter().enumerate().all(|(idx, &ch)| match idx {
        4 | 7 | 10 => ch == b'-',
        _ => ch.is_ascii_digit(),
    })
}

/// Structured breakdown of unaccounted / hidden volume space from scan and APFS metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenSpaceBreakdown {
    pub hidden_bytes: u64,
    pub purgeable_bytes: Option<u64>,
    pub clone_overlap_bytes: Option<u64>,
    pub dataless_file_count: u64,
    pub dataless_logical_bytes: u64,
    pub permission_denied_count: u64,
    pub snapshot_count: usize,
}

impl HiddenSpaceBreakdown {
    /// Builds a hidden-space breakdown from completed [`ScanStats`] and APFS snapshot count.
    #[must_use]
    pub fn from_stats(stats: &ScanStats, snapshot_count: usize) -> Self {
        Self {
            hidden_bytes: stats.hidden_space_bytes.unwrap_or(0),
            purgeable_bytes: stats.purgeable_bytes,
            clone_overlap_bytes: stats.clone_overlap_bytes,
            dataless_file_count: stats.dataless_file_count,
            dataless_logical_bytes: stats.dataless_logical_bytes,
            permission_denied_count: stats.permission_denied_count,
            snapshot_count,
        }
    }
}

/// macOS Full Disk Access status observed via non-destructive probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FullDiskAccessStatus {
    Granted,
    Limited,
    NotApplicable,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_volume_used_ratio_clamped() {
        let vol = VolumeInfo {
            name: "Macintosh HD".to_owned(),
            mount_point: PathBuf::from("/"),
            fs_type: "apfs".to_owned(),
            total_bytes: 1000,
            available_bytes: 250,
            used_bytes: 750,
            purgeable_bytes: None,
            is_internal: true,
            is_read_only: false,
        };
        assert!((vol.used_ratio() - 0.75).abs() < 1e-6);
    }

    #[test]
    fn test_apfs_snapshot_time_machine_date_and_display_label() {
        let tm = ApfsSnapshotInfo {
            name: "com.apple.TimeMachine.2026-12-08-143022.local".to_owned(),
            volume_path: PathBuf::from("/"),
            is_time_machine: true,
        };
        assert_eq!(tm.time_machine_date(), Some("2026-12-08-143022"));
        assert_eq!(tm.display_label(), "Time Machine · 2026-12-08 14:30:22");

        let malformed = ApfsSnapshotInfo {
            name: "com.apple.TimeMachine.2026-12-08-14302.local".to_owned(),
            volume_path: PathBuf::from("/"),
            is_time_machine: true,
        };
        assert_eq!(malformed.time_machine_date(), None);
        assert_eq!(malformed.display_label(), malformed.name);

        let backup = ApfsSnapshotInfo {
            name: "com.apple.TimeMachine.2026-12-08-143022.backup".to_owned(),
            volume_path: PathBuf::from("/"),
            is_time_machine: true,
        };
        assert_eq!(backup.time_machine_date(), None);
        assert_eq!(backup.display_label(), backup.name);

        let no_suffix = ApfsSnapshotInfo {
            name: "com.apple.TimeMachine.2026-12-08-143022".to_owned(),
            volume_path: PathBuf::from("/"),
            is_time_machine: true,
        };
        assert_eq!(no_suffix.time_machine_date(), None);

        let os_update = ApfsSnapshotInfo {
            name: "com.apple.os.update-9A8B7C".to_owned(),
            volume_path: PathBuf::from("/"),
            is_time_machine: false,
        };
        assert_eq!(os_update.time_machine_date(), None);
        assert_eq!(os_update.display_label(), "com.apple.os.update-9A8B7C");

        assert_eq!(
            parse_tm_local_snapshot_date("2026-12-08-143022"),
            Some("2026-12-08-143022")
        );
        assert_eq!(
            parse_tm_local_snapshot_date("com.apple.TimeMachine.2026-12-08-143022.local"),
            Some("2026-12-08-143022")
        );
        assert_eq!(
            parse_tm_local_snapshot_date("com.apple.TimeMachine.2026-12-08-143022.backup"),
            None
        );
        assert_eq!(
            parse_tm_local_snapshot_date("com.apple.TimeMachine.2026-12-08-143022"),
            None
        );
    }

    #[test]
    fn test_hidden_space_breakdown_from_stats() {
        let stats = ScanStats {
            hidden_space_bytes: Some(42_000),
            purgeable_bytes: Some(12_000),
            clone_overlap_bytes: Some(8_000),
            dataless_file_count: 5,
            dataless_logical_bytes: 99_000,
            permission_denied_count: 3,
            ..ScanStats::default()
        };
        let b = HiddenSpaceBreakdown::from_stats(&stats, 2);
        assert_eq!(
            b,
            HiddenSpaceBreakdown {
                hidden_bytes: 42_000,
                purgeable_bytes: Some(12_000),
                clone_overlap_bytes: Some(8_000),
                dataless_file_count: 5,
                dataless_logical_bytes: 99_000,
                permission_denied_count: 3,
                snapshot_count: 2,
            }
        );
        assert_eq!(
            HiddenSpaceBreakdown::from_stats(&ScanStats::default(), 0).hidden_bytes,
            0
        );
    }
}
