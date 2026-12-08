//! macOS-specific filesystem, volume, APFS snapshot, and Full Disk Access implementations.

pub(crate) mod apfs;
#[cfg(test)]
mod apfs_tests;
pub(crate) mod attr_parse;
#[cfg(test)]
mod attr_parse_tests;
pub(crate) mod fsevents;
pub(crate) mod fsevents_ffi;
pub(crate) mod fsevents_stream;
#[cfg(test)]
mod fsevents_tests;
pub(crate) mod purgeable;
pub(crate) mod scanner;
pub(crate) mod volumes;

use std::ffi::CString;
use std::io;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use sektor_core::CoreError;

use crate::fallback::map_io_error;

/// Converts a Unix filesystem path into a NUL-terminated [`CString`].
pub(crate) fn path_to_cstring(path: &Path) -> Result<CString, CoreError> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        CoreError::Validation(format!("path contains interior NUL: {}", path.display()))
    })
}

/// Opens a directory file descriptor wrapped in an RAII [`OwnedFd`].
///
/// Uses `O_RDONLY | O_DIRECTORY | O_CLOEXEC`, plus `O_NOFOLLOW` when `nofollow` is `true`.
pub(crate) fn open_dir_fd(path: &Path, nofollow: bool) -> Result<OwnedFd, CoreError> {
    let c_path = path_to_cstring(path)?;
    let mut flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    if nofollow {
        flags |= libc::O_NOFOLLOW;
    }

    #[allow(unsafe_code)]
    // SAFETY: `c_path` is a valid NUL-terminated C string; `open(2)` with `O_RDONLY` takes no mode.
    let raw_fd = unsafe { libc::open(c_path.as_ptr(), flags) };
    if raw_fd < 0 {
        return Err(io_err_to_core("open", path, &io::Error::last_os_error()));
    }

    #[allow(unsafe_code)]
    // SAFETY: `raw_fd >= 0` is a freshly opened file descriptor exclusively owned by this handle.
    Ok(unsafe { OwnedFd::from_raw_fd(raw_fd) })
}

/// Converts an OS I/O error into a [`CoreError`], preserving permission-denied classification.
pub(crate) fn io_err_to_core(op: &str, path: &Path, err: &io::Error) -> CoreError {
    if matches!(err.raw_os_error(), Some(libc::EACCES | libc::EPERM)) {
        return CoreError::Platform(format!("permission denied: {}: {err}", path.display()));
    }
    map_io_error(op, path, err)
}
