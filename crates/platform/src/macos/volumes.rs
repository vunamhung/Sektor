//! macOS mounted volume enumeration via `getfsstat(2)` and `statfs(2)`.

use std::collections::HashSet;
use std::mem::{MaybeUninit, size_of};
use std::path::{Path, PathBuf};
use std::ptr;

use sektor_core::VolumeInfo;

use crate::macos::path_to_cstring;
use crate::macos::purgeable::volume_purgeable_bytes;

const DATA_VOLUME_PATH: &str = "/System/Volumes/Data";
const SKIPPED_FS_TYPES: &[&str] = &["devfs", "autofs", "nullfs", "synthfs"];
/// From macOS `<sys/mount.h>`: filesystem resides on removable media (USB, SD, DMG).
const MNT_REMOVABLE: u32 = 0x0000_0200;

/// Lists mounted macOS volumes, excluding synthetic/pseudo mounts and unifying `/`
/// with `/System/Volumes/Data` container statistics.
#[must_use]
pub(crate) fn list_volumes() -> Vec<VolumeInfo> {
    #[allow(unsafe_code)]
    // SAFETY: Passing null buffer with size 0 queries the current mounted filesystem count.
    let raw_count = unsafe { libc::getfsstat(ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let Ok(base_count) = usize::try_from(raw_count) else {
        return Vec::new();
    };
    if base_count == 0 {
        return Vec::new();
    }

    // Reserve small headroom in case a volume mounts between the count query and fill call.
    let capacity = base_count.saturating_add(4);
    let Some(byte_len) = capacity.checked_mul(size_of::<libc::statfs>()) else {
        return Vec::new();
    };
    let Ok(buf_size) = libc::c_int::try_from(byte_len) else {
        return Vec::new();
    };

    let mut entries: Vec<MaybeUninit<libc::statfs>> = vec![MaybeUninit::uninit(); capacity];

    #[allow(unsafe_code)]
    // SAFETY: `entries` holds `capacity` writable `libc::statfs` slots totaling `buf_size` bytes.
    let actual = unsafe {
        libc::getfsstat(
            entries.as_mut_ptr().cast::<libc::statfs>(),
            buf_size,
            libc::MNT_NOWAIT,
        )
    };
    let Ok(filled) = usize::try_from(actual) else {
        return Vec::new();
    };
    let filled = filled.min(capacity);

    let data_stats = statfs_path(Path::new(DATA_VOLUME_PATH));
    let mut seen_mounts = HashSet::new();
    let mut volumes = Vec::new();

    for slot in entries.iter().take(filled) {
        #[allow(unsafe_code)]
        // SAFETY: `getfsstat` initialized the first `filled` slots of `entries`.
        let fs = unsafe { slot.assume_init_ref() };

        if let Some(volume) = statfs_to_volume_info(fs, data_stats.as_ref())
            && seen_mounts.insert(volume.mount_point.clone())
        {
            volumes.push(volume);
        }
    }

    volumes.sort_by(|a, b| {
        let a_root = a.mount_point == Path::new("/");
        let b_root = b.mount_point == Path::new("/");
        b_root
            .cmp(&a_root)
            .then_with(|| a.mount_point.cmp(&b.mount_point))
    });

    volumes
}

fn statfs_to_volume_info(
    fs: &libc::statfs,
    data_stats: Option<&libc::statfs>,
) -> Option<VolumeInfo> {
    let fs_type = c_char_array_to_string(&fs.f_fstypename);
    let mount_str = c_char_array_to_string(&fs.f_mntonname);

    if should_skip_mount(&fs_type, &mount_str, fs.f_flags) {
        return None;
    }

    let is_root = mount_str == "/";
    let stats_src = if is_root {
        data_stats.unwrap_or(fs)
    } else {
        fs
    };

    let mount_point = PathBuf::from(&mount_str);
    let name = if is_root {
        "Macintosh HD".to_owned()
    } else {
        mount_point
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .map_or_else(|| mount_str.clone(), ToOwned::to_owned)
    };

    let block_size = u64::from(stats_src.f_bsize);
    let total_bytes = stats_src.f_blocks.saturating_mul(block_size);
    let available_bytes = stats_src.f_bavail.saturating_mul(block_size);
    let free_bytes = stats_src.f_bfree.saturating_mul(block_size);
    let used_bytes = total_bytes.saturating_sub(free_bytes);

    let is_local = (stats_src.f_flags & libc::MNT_LOCAL.cast_unsigned()) != 0;
    let is_removable = (stats_src.f_flags & MNT_REMOVABLE) != 0;
    let is_internal = is_local && !is_removable;
    let is_read_only = (stats_src.f_flags & libc::MNT_RDONLY.cast_unsigned()) != 0;

    // Query purgeable space only on local writable volumes so dead network shares never block.
    let purgeable_bytes = if is_local && !is_read_only {
        let query_path = if is_root && data_stats.is_some() {
            Path::new(DATA_VOLUME_PATH)
        } else {
            mount_point.as_path()
        };
        volume_purgeable_bytes(query_path)
    } else {
        None
    };

    Some(VolumeInfo {
        name,
        mount_point,
        fs_type,
        total_bytes,
        available_bytes,
        used_bytes,
        purgeable_bytes,
        is_internal,
        is_read_only,
    })
}

pub(crate) fn should_skip_mount(fs_type: &str, mount_point: &str, flags: u32) -> bool {
    if mount_point.is_empty() || SKIPPED_FS_TYPES.contains(&fs_type) {
        return true;
    }
    if mount_point != "/" && (flags & libc::MNT_DONTBROWSE.cast_unsigned()) != 0 {
        return true;
    }
    mount_point == "/dev"
        || mount_point.starts_with("/dev/")
        || mount_point == "/System/Volumes"
        || mount_point.starts_with("/System/Volumes/")
}

fn statfs_path(path: &Path) -> Option<libc::statfs> {
    let c_path = path_to_cstring(path).ok()?;
    let mut buf = MaybeUninit::<libc::statfs>::zeroed();

    #[allow(unsafe_code)]
    // SAFETY: `c_path` is a valid NUL-terminated C string and `buf` points to writable `libc::statfs`.
    let rc = unsafe { libc::statfs(c_path.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }

    #[allow(unsafe_code)]
    // SAFETY: `statfs` returned 0 and fully initialized `buf`.
    Some(unsafe { buf.assume_init() })
}

fn c_char_array_to_string(chars: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c.cast_unsigned())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
