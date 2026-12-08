//! High-throughput macOS directory enumeration powered by `getattrlistbulk(2)`.

use std::cell::RefCell;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::path::Path;

use sektor_core::{CoreError, NodeKind};

use crate::DirEntryMeta;
use crate::fallback;
use crate::macos::attr_parse::{AttrCursor, for_each_record};
use crate::macos::{io_err_to_core, open_dir_fd};

/// 128 KiB bulk attribute transfer buffer per `getattrlistbulk(2)` call.
const BULK_BUF_SIZE: usize = 128 * 1024;

thread_local! {
    /// Per-thread reusable buffer so parallel directory scans avoid allocating 128 KiB per dir.
    static BULK_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// `enum vtype` constants from macOS `<sys/vnode.h>`.
const VREG: u32 = 1;
const VDIR: u32 = 2;
const VLNK: u32 = 5;
/// From macOS `<sys/stat.h>`: file is a dataless cloud stub (iCloud Drive / `FileProvider`).
const SF_DATALESS: u32 = 0x4000_0000;

/// Reads all direct entries of `path` using `getattrlistbulk(2)` and `fstat(2)`.
///
/// Falls back cleanly to [`fallback::read_dir_entries`] if the underlying filesystem
/// rejects `getattrlistbulk(2)` with `ENOTSUP` / `EOPNOTSUPP`.
pub(crate) fn read_dir_entries(path: &Path) -> Result<Vec<DirEntryMeta>, CoreError> {
    let dir_fd = open_dir_fd(path, true)?;

    let result = BULK_BUF.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if guard.len() < BULK_BUF_SIZE {
                guard.resize(BULK_BUF_SIZE, 0);
            }
            read_dir_with_buf(dir_fd.as_raw_fd(), path, &mut guard)
        } else {
            let mut local_buf = vec![0u8; BULK_BUF_SIZE];
            read_dir_with_buf(dir_fd.as_raw_fd(), path, &mut local_buf)
        }
    });

    match result {
        BulkOutcome::Done(entries) => Ok(entries),
        BulkOutcome::NotSupported => {
            tracing::debug!(
                path = %path.display(),
                "getattrlistbulk unsupported; falling back to std::fs::read_dir"
            );
            drop(dir_fd);
            fallback::read_dir_entries(path)
        }
        BulkOutcome::Err(err) => Err(err),
    }
}

enum BulkOutcome {
    Done(Vec<DirEntryMeta>),
    NotSupported,
    Err(CoreError),
}

fn read_dir_with_buf(raw_fd: libc::c_int, path: &Path, buf: &mut [u8]) -> BulkOutcome {
    let mut attr_list = build_dir_attrlist();
    let mut entries = Vec::new();
    let mut fallback_dev: Option<u64> = None;

    loop {
        #[allow(unsafe_code)]
        // SAFETY: `raw_fd` is a valid open directory fd; `attr_list` is an initialized
        // `libc::attrlist`; `buf` is a valid writable byte slice of `buf.len()` bytes.
        let ret = unsafe {
            libc::getattrlistbulk(
                raw_fd,
                (&raw mut attr_list).cast::<libc::c_void>(),
                buf.as_mut_ptr().cast::<libc::c_void>(),
                buf.len(),
                0,
            )
        };

        if ret < 0 {
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ENOTSUP | libc::EOPNOTSUPP) => return BulkOutcome::NotSupported,
                _ => return BulkOutcome::Err(io_err_to_core("getattrlistbulk", path, &err)),
            }
        }

        if ret == 0 {
            break;
        }

        let Ok(count) = usize::try_from(ret) else {
            break;
        };

        for_each_record(buf, count, |cursor| {
            if let Some(mut entry) = parse_dir_record(cursor, 0) {
                if entry.dev == 0 {
                    let dev =
                        *fallback_dev.get_or_insert_with(|| fstat_dev(raw_fd, path).unwrap_or(0));
                    entry.dev = dev;
                }
                entries.push(entry);
            }
        });
    }

    BulkOutcome::Done(entries)
}

fn build_dir_attrlist() -> libc::attrlist {
    libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS
            | libc::ATTR_CMN_NAME
            | libc::ATTR_CMN_DEVID
            | libc::ATTR_CMN_OBJTYPE
            | libc::ATTR_CMN_MODTIME
            | libc::ATTR_CMN_FLAGS
            | libc::ATTR_CMN_FILEID,
        volattr: 0,
        dirattr: 0,
        fileattr: libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_TOTALSIZE | libc::ATTR_FILE_ALLOCSIZE,
        forkattr: 0,
    }
}

fn fstat_dev(raw_fd: libc::c_int, path: &Path) -> Result<u64, CoreError> {
    let mut stat_buf = MaybeUninit::<libc::stat>::zeroed();

    #[allow(unsafe_code)]
    // SAFETY: `raw_fd` is a valid open file descriptor and `stat_buf` points to writable `libc::stat`.
    let rc = unsafe { libc::fstat(raw_fd, stat_buf.as_mut_ptr()) };
    if rc != 0 {
        return Err(io_err_to_core("fstat", path, &io::Error::last_os_error()));
    }

    #[allow(unsafe_code)]
    // SAFETY: `fstat` succeeded and fully initialized `stat_buf`.
    let st = unsafe { stat_buf.assume_init() };
    Ok(u64::from(st.st_dev.cast_unsigned()))
}

/// Parses a single `getattrlistbulk` record strictly in Apple's documented attribute order,
/// checking each bit in `returned` before advancing the cursor.
pub(crate) fn parse_dir_record(
    mut cursor: AttrCursor<'_>,
    fallback_dev: u64,
) -> Option<DirEntryMeta> {
    let returned = cursor.read_returned_attrs()?;

    let name = if (returned.commonattr & libc::ATTR_CMN_NAME) != 0 {
        cursor.read_attr_name()?
    } else {
        return None;
    };

    let dev = if (returned.commonattr & libc::ATTR_CMN_DEVID) != 0 {
        cursor.read_dev_id()?
    } else {
        fallback_dev
    };

    let kind = if (returned.commonattr & libc::ATTR_CMN_OBJTYPE) != 0 {
        match cursor.read_u32()? {
            VREG => NodeKind::File,
            VDIR => NodeKind::Directory,
            VLNK => NodeKind::Symlink,
            _ => NodeKind::Other,
        }
    } else {
        NodeKind::Other
    };

    let modified_epoch = if (returned.commonattr & libc::ATTR_CMN_MODTIME) != 0 {
        cursor.read_timespec_secs()?
    } else {
        0
    };

    let bsd_flags = if (returned.commonattr & libc::ATTR_CMN_FLAGS) != 0 {
        cursor.read_u32()?
    } else {
        0
    };
    let cloud_dataless = (bsd_flags & SF_DATALESS) != 0;

    let inode = if (returned.commonattr & libc::ATTR_CMN_FILEID) != 0 {
        cursor.read_u64()?
    } else {
        0
    };

    let link_count = if (returned.fileattr & libc::ATTR_FILE_LINKCOUNT) != 0 {
        cursor.read_u32()?
    } else {
        1
    };

    let logical_size = if (returned.fileattr & libc::ATTR_FILE_TOTALSIZE) != 0 {
        u64::try_from(cursor.read_i64()?).unwrap_or(0)
    } else {
        0
    };

    let raw_physical_size = if (returned.fileattr & libc::ATTR_FILE_ALLOCSIZE) != 0 {
        u64::try_from(cursor.read_i64()?).unwrap_or(0)
    } else {
        0
    };
    // Cloud-only iCloud/FileProvider stubs occupy no local data blocks; never inflate disk usage.
    let physical_size = if cloud_dataless { 0 } else { raw_physical_size };

    if name.is_empty() || name == "." || name == ".." {
        return None;
    }

    Some(DirEntryMeta {
        name,
        kind,
        physical_size,
        logical_size,
        modified_epoch,
        dev,
        inode,
        link_count,
        cloud_dataless,
    })
}
