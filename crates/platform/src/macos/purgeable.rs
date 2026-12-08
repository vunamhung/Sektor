//! Fast, zero-subprocess macOS volume purgeable space lookup via `CoreFoundation`.

use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use crate::macos::fsevents_ffi::CfRef;

type CfPtr = *const c_void;

/// `kCFNumberSInt64Type` from `<CoreFoundation/CFNumber.h>`.
const K_CF_NUMBER_SINT64_TYPE: isize = 4;

#[allow(unsafe_code)]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFURLVolumeAvailableCapacityKey: CfPtr;
    static kCFURLVolumeAvailableCapacityForImportantUsageKey: CfPtr;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: CfPtr,
        buffer: *const u8,
        buf_len: isize,
        is_directory: u8,
    ) -> CfPtr;
    fn CFURLCopyResourcePropertyForKey(
        url: CfPtr,
        key: CfPtr,
        property_value_type_ref_ptr: *mut CfPtr,
        error: *mut CfPtr,
    ) -> u8;
    fn CFGetTypeID(cf: CfPtr) -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: CfPtr, the_type: isize, value_ptr: *mut c_void) -> u8;
}

/// Returns estimated purgeable bytes on `mount` using Apple's `CoreFoundation` capacity keys.
///
/// Computed as `volumeAvailableCapacityForImportantUsage - volumeAvailableCapacity` in under
/// 1 ms without spawning subprocesses. Returns `None` if `mount` does not exist or the volume
/// does not expose both capacity properties.
#[must_use]
pub(crate) fn volume_purgeable_bytes(mount: &Path) -> Option<u64> {
    let bytes = mount.as_os_str().as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let len = isize::try_from(bytes.len()).ok()?;

    #[allow(unsafe_code)]
    // SAFETY: `bytes.as_ptr()` is valid for `len` bytes; `NULL` selects the default CF allocator.
    let url = CfRef::new(unsafe {
        CFURLCreateFromFileSystemRepresentation(ptr::null(), bytes.as_ptr(), len, 1)
    })?;

    #[allow(unsafe_code)]
    // SAFETY: `CoreFoundation` exports both `CFStringRef` keys as immutable global pointers.
    let (important_key, avail_key) = unsafe {
        (
            kCFURLVolumeAvailableCapacityForImportantUsageKey,
            kCFURLVolumeAvailableCapacityKey,
        )
    };
    if important_key.is_null() || avail_key.is_null() {
        return None;
    }

    let important = copy_u64_resource_property(&url, important_key)?;
    let available = copy_u64_resource_property(&url, avail_key)?;
    Some(important.saturating_sub(available))
}

fn copy_u64_resource_property(url: &CfRef, key: CfPtr) -> Option<u64> {
    let mut raw_val: CfPtr = ptr::null();

    #[allow(unsafe_code)]
    // SAFETY: `url` is a valid `CFURLRef`, `key` is a valid non-null `CFStringRef`,
    // `raw_val` is a valid out-pointer, and `NULL` error skips allocating a `CFErrorRef`.
    let ok = unsafe {
        CFURLCopyResourcePropertyForKey(url.as_ptr(), key, &raw mut raw_val, ptr::null_mut())
    };
    if ok == 0 {
        return None;
    }

    // Wrap immediately so the +1 retained `CFTypeRef` is released on every exit path.
    let cf_val = CfRef::new(raw_val)?;

    #[allow(unsafe_code)]
    // SAFETY: `cf_val` is a valid non-null `CFTypeRef`.
    let is_number = unsafe { CFGetTypeID(cf_val.as_ptr()) == CFNumberGetTypeID() };
    if !is_number {
        return None;
    }

    let mut signed_val: i64 = 0;
    #[allow(unsafe_code)]
    // SAFETY: `cf_val` is verified as a `CFNumberRef` and `signed_val` matches `kCFNumberSInt64Type`.
    let converted = unsafe {
        CFNumberGetValue(
            cf_val.as_ptr(),
            K_CF_NUMBER_SINT64_TYPE,
            (&raw mut signed_val).cast::<c_void>(),
        )
    };
    if converted == 0 {
        return None;
    }

    u64::try_from(signed_val).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_purgeable_bytes_succeeds_on_root_and_returns_none_for_invalid_paths() {
        let purgeable = volume_purgeable_bytes(Path::new("/"));
        assert!(
            purgeable.is_some(),
            "macOS root volume should report purgeable capacity"
        );

        assert_eq!(volume_purgeable_bytes(Path::new("")), None);
        assert_eq!(
            volume_purgeable_bytes(Path::new("/nonexistent-sektor-purgeable-mount")),
            None
        );
    }
}
