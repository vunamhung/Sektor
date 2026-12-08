use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use parking_lot::Mutex;
use sektor_platform::{macos_data_volume_dev, macos_firmlinks, stat_dev};

const HARDLINK_SHARDS: usize = 64;

/// 64-shard concurrent deduplication table for hard-linked `(dev, inode)` pairs.
pub(crate) struct HardlinkTable {
    shards: Vec<Mutex<HashSet<(u64, u64)>>>,
}

impl HardlinkTable {
    pub(crate) fn new() -> Self {
        let shards = (0..HARDLINK_SHARDS)
            .map(|_| Mutex::new(HashSet::new()))
            .collect();
        Self { shards }
    }

    /// Returns `true` if `(dev, inode)` was already recorded, or inserts it and returns `false`.
    pub(crate) fn is_duplicate(&self, dev: u64, inode: u64) -> bool {
        let mixed = inode.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ dev;
        let idx = usize::try_from(mixed & 63).unwrap_or(0);
        let mut shard = self.shards[idx].lock();
        !shard.insert((dev, inode))
    }
}

/// Enforces single-volume mount boundaries and macOS APFS firmlink traversal rules.
pub(crate) struct MountGuard {
    root_dev: Option<u64>,
    is_root_scan: bool,
    skip_cloud_storage: bool,
    firmlinks: HashSet<PathBuf>,
    data_dev: Option<u64>,
}

impl MountGuard {
    pub(crate) fn for_root(root_path: &Path) -> Self {
        let root_dev = stat_dev(root_path).ok();
        let is_root_scan = root_path == Path::new("/");
        let skip_cloud_storage = !contains_cloud_storage(root_path);
        let (firmlinks, data_dev) = if is_root_scan {
            (
                macos_firmlinks().into_iter().collect(),
                macos_data_volume_dev(),
            )
        } else {
            (HashSet::new(), None)
        };
        Self {
            root_dev,
            is_root_scan,
            skip_cloud_storage,
            firmlinks,
            data_dev,
        }
    }

    /// Returns `(should_descend, child_in_firmlink)` for a child directory.
    pub(crate) fn should_descend(
        &self,
        child_path: &Path,
        child_dev: u64,
        in_firmlink: bool,
    ) -> (bool, bool) {
        if self.skip_cloud_storage && is_cloud_storage_dir(child_path) {
            return (false, false);
        }
        if self.is_root_scan {
            if is_skipped_root_mount(child_path) {
                return (false, false);
            }
            let enters_firmlink = in_firmlink || self.firmlinks.contains(child_path);
            let Some(root_dev) = self.root_dev.filter(|&dev| dev != 0) else {
                return (true, enters_firmlink);
            };
            if child_dev == 0 || child_dev == root_dev {
                return (true, enters_firmlink);
            }
            if enters_firmlink
                && self
                    .data_dev
                    .is_some_and(|dev| dev != 0 && dev == child_dev)
            {
                return (true, true);
            }
            return (false, false);
        }

        let Some(root_dev) = self.root_dev.filter(|&dev| dev != 0) else {
            return (true, false);
        };
        if child_dev == 0 || child_dev == root_dev {
            (true, false)
        } else {
            (false, false)
        }
    }

    /// Returns `true` when `dev` is permitted inside `dir_path`.
    pub(crate) fn allows_entry_dev(&self, dir_path: &Path, dev: u64, in_firmlink: bool) -> bool {
        self.should_descend(dir_path, dev, in_firmlink).0
    }

    /// Returns `true` when scanning `/` and `abs_path` equals or resides inside a firmlink.
    pub(crate) fn is_inside_firmlink(&self, abs_path: &Path) -> bool {
        self.is_root_scan
            && self
                .firmlinks
                .iter()
                .any(|firmlink| abs_path.starts_with(firmlink))
    }
}

fn is_skipped_root_mount(path: &Path) -> bool {
    path == Path::new("/System/Volumes")
        || path == Path::new("/Volumes")
        || path == Path::new("/dev")
}

fn is_cloud_storage_dir(path: &Path) -> bool {
    path.ends_with(Path::new("Library/CloudStorage"))
}

pub(crate) fn contains_cloud_storage(path: &Path) -> bool {
    let mut prev_library = false;
    for comp in path.components() {
        match comp {
            Component::Normal(part) if prev_library && part == "CloudStorage" => return true,
            Component::Normal(part) => prev_library = part == "Library",
            _ => prev_library = false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hardlink_table_deduplicates_only_second_sight() {
        let table = HardlinkTable::new();
        assert!(!table.is_duplicate(1, 42));
        assert!(table.is_duplicate(1, 42));
        assert!(!table.is_duplicate(2, 42));
        assert!(!table.is_duplicate(1, 43));
    }

    #[test]
    fn test_mount_guard_root_scan_handles_firmlinks_and_skips_synthetic() {
        let guard = MountGuard {
            root_dev: Some(10),
            is_root_scan: true,
            skip_cloud_storage: true,
            firmlinks: [PathBuf::from("/Users"), PathBuf::from("/Volumes")]
                .into_iter()
                .collect(),
            data_dev: Some(20),
        };

        assert_eq!(
            guard.should_descend(Path::new("/System/Volumes"), 10, false),
            (false, false)
        );
        assert_eq!(
            guard.should_descend(Path::new("/Volumes"), 20, false),
            (false, false)
        );
        assert_eq!(
            guard.should_descend(Path::new("/dev"), 30, false),
            (false, false)
        );
        assert_eq!(
            guard.should_descend(Path::new("/System"), 10, false),
            (true, false)
        );
        assert_eq!(
            guard.should_descend(Path::new("/Users"), 20, false),
            (true, true)
        );
        assert_eq!(
            guard.should_descend(Path::new("/Users/alice"), 20, true),
            (true, true)
        );
        assert_eq!(
            guard.should_descend(Path::new("/Users/alice/usb"), 99, true),
            (false, false)
        );
        assert_eq!(
            guard.should_descend(Path::new("/other_data_mount"), 20, false),
            (false, false)
        );
        assert!(guard.is_inside_firmlink(Path::new("/Users")));
        assert!(guard.is_inside_firmlink(Path::new("/Users/alice/Desktop")));
        assert!(!guard.is_inside_firmlink(Path::new("/System")));
        assert!(!guard.is_inside_firmlink(Path::new("/Users2/alice")));
    }

    #[test]
    fn test_mount_guard_non_root_blocks_cross_device() {
        let guard = MountGuard {
            root_dev: Some(20),
            is_root_scan: false,
            skip_cloud_storage: true,
            firmlinks: [PathBuf::from("/Users")].into_iter().collect(),
            data_dev: None,
        };

        assert!(!guard.is_inside_firmlink(Path::new("/Users/alice")));

        assert_eq!(
            guard.should_descend(Path::new("/Users/alice/docs"), 20, false),
            (true, false)
        );
        assert_eq!(
            guard.should_descend(Path::new("/Users/alice/mnt"), 99, false),
            (false, false)
        );
        assert_eq!(
            guard.should_descend(Path::new("/Users/alice/no_dev"), 0, false),
            (true, false)
        );
    }

    #[test]
    fn test_mount_guard_skips_cloud_storage_unless_explicitly_targeted() {
        let cs = Path::new("/Users/alice/Library/CloudStorage");
        let other = Path::new("/Users/alice/MyLibrary/CloudStorage");
        let sub = Path::new("/Users/alice/Library/CloudStorage/Drive/Sub");
        let broad = MountGuard::for_root(Path::new("/Users/alice"));
        assert_eq!(broad.should_descend(cs, 0, false), (false, false));
        assert_eq!(broad.should_descend(other, 0, false), (true, false));
        let fs_root = MountGuard::for_root(Path::new("/"));
        assert_eq!(fs_root.should_descend(cs, 0, true), (false, false));

        let direct = MountGuard::for_root(cs);
        assert_eq!(direct.should_descend(cs, 0, false), (true, false));
        let nested = MountGuard::for_root(Path::new("/Users/alice/Library/CloudStorage/Drive"));
        assert_eq!(nested.should_descend(sub, 0, false), (true, false));
    }
}
