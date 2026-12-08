//! Cross-platform safe `std::fs` directory scanning and volume fallbacks.

use std::fs::{self, Metadata};
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sektor_core::{CoreError, NodeKind};

use crate::DirEntryMeta;

/// Reads directory entries using `std::fs::read_dir` and `symlink_metadata`.
pub(crate) fn read_dir_entries(path: &Path) -> Result<Vec<DirEntryMeta>, CoreError> {
    let dir_iter = fs::read_dir(path).map_err(|err| map_io_error("read_dir", path, &err))?;
    let mut entries = Vec::new();

    for entry_result in dir_iter {
        let entry = match entry_result {
            Ok(e) => e,
            Err(err) => {
                tracing::debug!(path = %path.display(), error = %err, "skipping unreadable dir entry");
                continue;
            }
        };

        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." {
            continue;
        }

        let entry_path = entry.path();
        let meta = match fs::symlink_metadata(&entry_path) {
            Ok(m) => m,
            Err(err) => {
                tracing::debug!(
                    path = %entry_path.display(),
                    error = %err,
                    "skipping entry whose metadata could not be read"
                );
                continue;
            }
        };

        entries.push(metadata_to_entry(name, &meta));
    }

    Ok(entries)
}

/// Returns the device identifier (`st_dev`) of `path` on Unix or `0` elsewhere.
pub(crate) fn stat_dev(path: &Path) -> Result<u64, CoreError> {
    let meta = fs::metadata(path).map_err(|err| map_io_error("stat", path, &err))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(normalize_dev(meta.dev()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Ok(0)
    }
}

/// Non-macOS fallback volume list.
#[cfg(not(target_os = "macos"))]
pub(crate) fn list_volumes() -> Vec<sektor_core::VolumeInfo> {
    Vec::new()
}

pub(crate) fn map_io_error(op: &str, path: &Path, err: &io::Error) -> CoreError {
    match err.kind() {
        io::ErrorKind::PermissionDenied => {
            CoreError::Platform(format!("permission denied: {}: {err}", path.display()))
        }
        io::ErrorKind::NotFound => CoreError::NotFound(path.display().to_string()),
        _ => CoreError::Platform(format!("{op} {}: {err}", path.display())),
    }
}

fn metadata_to_entry(name: String, meta: &Metadata) -> DirEntryMeta {
    let ft = meta.file_type();
    let kind = if ft.is_dir() {
        NodeKind::Directory
    } else if ft.is_file() {
        NodeKind::File
    } else if ft.is_symlink() {
        NodeKind::Symlink
    } else {
        NodeKind::Other
    };

    let modified_epoch = meta.modified().ok().map_or(0, system_time_to_epoch_secs);

    let (physical_size, logical_size, dev, inode, link_count) = extract_platform_meta(kind, meta);

    DirEntryMeta {
        name,
        kind,
        physical_size,
        logical_size,
        modified_epoch,
        dev,
        inode,
        link_count,
        cloud_dataless: false,
    }
}

#[cfg(target_os = "macos")]
#[allow(clippy::cast_possible_truncation)]
fn normalize_dev(raw_dev: u64) -> u64 {
    // macOS `dev_t` is `i32`, which `MetadataExt::dev()` sign-extends to `u64`.
    // Zero-extend the lower 32 bits to match `u64::from(st_dev.cast_unsigned())`.
    u64::from(raw_dev as u32)
}

#[cfg(all(unix, not(target_os = "macos")))]
const fn normalize_dev(raw_dev: u64) -> u64 {
    raw_dev
}

#[cfg(unix)]
fn extract_platform_meta(kind: NodeKind, meta: &Metadata) -> (u64, u64, u64, u64, u32) {
    use std::os::unix::fs::MetadataExt;

    let dev = normalize_dev(meta.dev());
    if kind == NodeKind::Directory {
        return (0, 0, dev, meta.ino(), 1);
    }

    let physical_size = meta.blocks().saturating_mul(512);
    let logical_size = meta.len();
    let link_count = u32::try_from(meta.nlink()).unwrap_or(u32::MAX);
    (physical_size, logical_size, dev, meta.ino(), link_count)
}

#[cfg(not(unix))]
fn extract_platform_meta(kind: NodeKind, meta: &Metadata) -> (u64, u64, u64, u64, u32) {
    let size = if kind == NodeKind::Directory {
        0
    } else {
        meta.len()
    };
    (size, size, 0, 0, 1)
}

fn system_time_to_epoch_secs(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => i64::try_from(dur.as_secs()).unwrap_or(i64::MAX),
        Err(err) => {
            let secs = i64::try_from(err.duration().as_secs()).unwrap_or(i64::MAX);
            secs.saturating_neg()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_dev_matches_read_dir_entry_dev() {
        let dir = tempfile::tempdir().expect("create tempdir");
        fs::write(dir.path().join("probe.bin"), b"dev-parity").expect("write probe file");

        let dir_dev = crate::stat_dev(dir.path()).expect("stat_dev tempdir");
        let entries = crate::read_dir_entries(dir.path()).expect("read_dir_entries");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].dev, dir_dev);

        let fb_entries = read_dir_entries(dir.path()).expect("fallback read_dir_entries");
        assert_eq!(fb_entries.len(), 1);
        assert_eq!(fb_entries[0].dev, dir_dev);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn normalize_dev_zero_extends_sign_extended_i32() {
        for raw_i32 in [0x0100_0004_i32, i32::MIN, -1_073_741_823_i32, -1_i32] {
            #[allow(clippy::cast_sign_loss)]
            let sign_extended = raw_i32 as u64;
            let expected = u64::from(raw_i32.cast_unsigned());
            assert_eq!(normalize_dev(sign_extended), expected);
        }
    }
}
