//! macOS APFS firmlinks, Data volume lookup, APFS snapshot listing, and Full Disk Access probe.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sektor_core::{ApfsSnapshotInfo, CoreError, FullDiskAccessStatus};

use crate::macos::attr_parse::for_each_record;
use crate::macos::open_dir_fd;

const FIRMLINKS_PATH: &str = "/usr/share/firmlinks";
pub(crate) const DATA_VOLUME_PATH: &str = "/System/Volumes/Data";
const TCC_DB_PATH: &str = "/Library/Application Support/com.apple.TCC/TCC.db";
pub(crate) const TIME_MACHINE_PREFIX: &str = "com.apple.TimeMachine.";
const SNAPSHOT_BUF_SIZE: usize = 16 * 1024;

#[allow(unsafe_code)]
unsafe extern "C" {
    fn fs_snapshot_list(
        dirfd: libc::c_int,
        nameattr: *mut libc::attrlist,
        attrbuf: *mut libc::c_void,
        bufsize: libc::size_t,
        flags: u32,
    ) -> libc::c_int;
}

/// Reads and parses `/usr/share/firmlinks` into virtual mount paths prefixed with `/`.
#[must_use]
pub(crate) fn macos_firmlinks() -> Vec<PathBuf> {
    let Ok(content) = fs::read_to_string(FIRMLINKS_PATH) else {
        return Vec::new();
    };
    parse_firmlinks(&content)
}

/// Parses the tab-separated `<virtual_rel>\t<data_rel>` format of `/usr/share/firmlinks`.
#[must_use]
pub(crate) fn parse_firmlinks(content: &str) -> Vec<PathBuf> {
    content
        .lines()
        .filter_map(|raw| {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let lhs = line.split('\t').next()?.trim();
            let rel = lhs.trim_start_matches('/');
            if rel.is_empty() {
                return None;
            }
            Some(PathBuf::from(format!("/{rel}")))
        })
        .collect()
}

/// Returns the `st_dev` device identifier of `/System/Volumes/Data`, if available.
#[must_use]
pub(crate) fn macos_data_volume_dev() -> Option<u64> {
    crate::stat_dev(Path::new(DATA_VOLUME_PATH)).ok()
}

/// Lists APFS local snapshots mounted on `volume_path` via `fs_snapshot_list(2)`.
///
/// On macOS Catalina+, Time Machine local snapshots live on `/System/Volumes/Data` rather than
/// the sealed root snapshot `/`. When querying `/`, this merges snapshots from
/// `/System/Volumes/Data` (if present) and `/`, deduplicated by snapshot name.
/// Returns an empty vector gracefully on non-APFS volumes, missing paths, or permission errors.
#[must_use]
pub(crate) fn list_apfs_snapshots(volume_path: &Path) -> Vec<ApfsSnapshotInfo> {
    if volume_path == Path::new("/") {
        let data_path = Path::new(DATA_VOLUME_PATH);
        let data_snaps = if data_path.exists() {
            list_apfs_snapshots_single(data_path)
        } else {
            Vec::new()
        };
        let root_snaps = list_apfs_snapshots_single(volume_path);
        return merge_snapshots(data_snaps, root_snaps);
    }
    list_apfs_snapshots_single(volume_path)
}

pub(crate) fn merge_snapshots(
    primary: Vec<ApfsSnapshotInfo>,
    secondary: Vec<ApfsSnapshotInfo>,
) -> Vec<ApfsSnapshotInfo> {
    let mut seen = HashSet::new();
    let mut merged = Vec::with_capacity(primary.len() + secondary.len());
    for snap in primary.into_iter().chain(secondary) {
        if seen.insert(snap.name.clone()) {
            merged.push(snap);
        }
    }
    merged
}

fn list_apfs_snapshots_single(volume_path: &Path) -> Vec<ApfsSnapshotInfo> {
    let Ok(dir_fd) = open_dir_fd(volume_path, false) else {
        return Vec::new();
    };

    let mut attr_list = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS | libc::ATTR_CMN_NAME,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };

    let mut buf = vec![0u8; SNAPSHOT_BUF_SIZE];
    let mut snapshots = Vec::new();

    loop {
        #[allow(unsafe_code)]
        // SAFETY: `dir_fd` is a valid open directory fd; `attr_list` is an initialized
        // `libc::attrlist`; `buf` is a writable byte buffer of `buf.len()` bytes.
        let ret = unsafe {
            fs_snapshot_list(
                dir_fd.as_raw_fd(),
                &raw mut attr_list,
                buf.as_mut_ptr().cast::<libc::c_void>(),
                buf.len(),
                0,
            )
        };

        if ret < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            tracing::debug!(
                path = %volume_path.display(),
                error = %err,
                "fs_snapshot_list unavailable or denied"
            );
            break;
        }

        if ret == 0 {
            break;
        }

        let Ok(count) = usize::try_from(ret) else {
            break;
        };

        for_each_record(&buf, count, |mut cursor| {
            let Some(returned) = cursor.read_returned_attrs() else {
                return;
            };
            if (returned.commonattr & libc::ATTR_CMN_NAME) == 0 {
                return;
            }
            let Some(name) = cursor.read_attr_name() else {
                return;
            };
            if name.is_empty() {
                return;
            }
            snapshots.push(ApfsSnapshotInfo {
                is_time_machine: name.starts_with(TIME_MACHINE_PREFIX),
                name,
                volume_path: volume_path.to_path_buf(),
            });
        });
    }

    snapshots
}

/// Probes read access to the system TCC database to determine Full Disk Access status.
#[must_use]
pub(crate) fn check_full_disk_access() -> FullDiskAccessStatus {
    if File::open(TCC_DB_PATH).is_ok() {
        FullDiskAccessStatus::Granted
    } else {
        FullDiskAccessStatus::Limited
    }
}

/// Deletes local APFS Time Machine snapshots matching `date_or_name` via `tmutil`.
pub(crate) fn delete_apfs_snapshot(date_or_name: &str) -> Result<(), CoreError> {
    let date = extract_snapshot_date(date_or_name)?;
    let output = Command::new("tmutil")
        .args(["deletelocalsnapshots", date])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| CoreError::Platform(format!("launch tmutil: {err}")))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = [stderr.trim(), stdout.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("tmutil exited without error details");

    let lowered = detail.to_ascii_lowercase();
    let needs_admin = ["permission", "privilege", "root", "not permitted"]
        .iter()
        .any(|needle| lowered.contains(needle));
    let hint = if needs_admin {
        " (administrator privileges or Full Disk Access may be required)"
    } else {
        ""
    };

    Err(CoreError::Platform(format!(
        "tmutil deletelocalsnapshots {date} failed ({}): {detail}{hint}",
        output.status
    )))
}

/// Extracts and strictly validates a `YYYY-MM-DD-HHMMSS` timestamp from either a raw date
/// or a full `com.apple.TimeMachine.<date>.local` snapshot name.
pub(crate) fn extract_snapshot_date(date_or_name: &str) -> Result<&str, CoreError> {
    sektor_core::parse_tm_local_snapshot_date(date_or_name).ok_or_else(|| {
        CoreError::Validation(format!(
            "invalid APFS snapshot date or name (expected YYYY-MM-DD-HHMMSS): {date_or_name}"
        ))
    })
}
