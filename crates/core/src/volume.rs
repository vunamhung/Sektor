use std::path::PathBuf;

use serde::{Deserialize, Serialize};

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
}
