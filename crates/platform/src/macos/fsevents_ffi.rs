//! Raw macOS `CoreServices` `FSEvents`, `CoreFoundation`, and GCD FFI bindings with RAII guards.

use std::ffi::{CStr, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{self, NonNull};

pub(crate) const K_FS_CREATE_FLAG_NO_DEFER: u32 = 0x0000_0002;
pub(crate) const K_FS_CREATE_FLAG_WATCH_ROOT: u32 = 0x0000_0004;
pub(crate) const K_FS_EVENT_FLAG_MUST_SCAN_SUBDIRS: u32 = 0x0000_0001;
pub(crate) const K_FS_EVENT_FLAG_USER_DROPPED: u32 = 0x0000_0002;
pub(crate) const K_FS_EVENT_FLAG_KERNEL_DROPPED: u32 = 0x0000_0004;
pub(crate) const K_FS_EVENT_FLAG_IDS_WRAPPED: u32 = 0x0000_0008;
pub(crate) const K_FS_EVENT_FLAG_HISTORY_DONE: u32 = 0x0000_0010;
pub(crate) const K_FS_EVENT_FLAG_ROOT_CHANGED: u32 = 0x0000_0020;
pub(crate) const K_FS_EVENT_ID_SINCE_NOW: u64 = u64::MAX;
pub(crate) const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

type CfPtr = *const c_void;
type MutPtr = *mut c_void;

pub(crate) type FsEventStreamCallback =
    extern "C" fn(CfPtr, MutPtr, usize, MutPtr, *const u32, *const u64);

#[repr(C)]
pub(crate) struct CFUUIDBytes {
    pub(crate) bytes: [u8; 16],
}

#[repr(C)]
pub(crate) struct FSEventStreamContext {
    pub(crate) version: isize,
    pub(crate) info: MutPtr,
    pub(crate) retain: Option<extern "C" fn(CfPtr) -> CfPtr>,
    pub(crate) release: Option<extern "C" fn(CfPtr)>,
    pub(crate) copy_description: Option<extern "C" fn(CfPtr) -> CfPtr>,
}

#[allow(unsafe_code)]
#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    pub(crate) fn FSEventsGetCurrentEventId() -> u64;
    pub(crate) fn FSEventsCopyUUIDForDevice(dev: libc::dev_t) -> CfPtr;
    pub(crate) fn FSEventStreamCreate(
        alloc: CfPtr,
        cb: FsEventStreamCallback,
        ctx: *mut FSEventStreamContext,
        paths: CfPtr,
        since: u64,
        latency: f64,
        flags: u32,
    ) -> MutPtr;
    pub(crate) fn FSEventStreamSetDispatchQueue(stream: MutPtr, queue: MutPtr);
    pub(crate) fn FSEventStreamStart(stream: MutPtr) -> u8;
    pub(crate) fn FSEventStreamStop(stream: MutPtr);
    pub(crate) fn FSEventStreamInvalidate(stream: MutPtr);
    pub(crate) fn FSEventStreamRelease(stream: MutPtr);
}

#[allow(unsafe_code)]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub(crate) static kCFTypeArrayCallBacks: c_void;
    pub(crate) fn CFStringCreateWithBytes(
        alloc: CfPtr,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external: u8,
    ) -> CfPtr;
    pub(crate) fn CFArrayCreate(alloc: CfPtr, vals: *const CfPtr, n: isize, cbs: CfPtr) -> CfPtr;
    pub(crate) fn CFUUIDGetUUIDBytes(uuid: CfPtr) -> CFUUIDBytes;
    pub(crate) fn CFRelease(cf: CfPtr);
}

#[allow(unsafe_code)]
unsafe extern "C" {
    pub(crate) fn dispatch_queue_create(label: *const c_char, attr: CfPtr) -> MutPtr;
    pub(crate) fn dispatch_release(object: MutPtr);
}

/// Owned `CoreFoundation` handle that calls `CFRelease` on drop.
pub(crate) struct CfRef(NonNull<c_void>);

impl CfRef {
    pub(crate) fn new(ptr: CfPtr) -> Option<Self> {
        NonNull::new(ptr.cast_mut()).map(Self)
    }

    pub(crate) const fn as_ptr(&self) -> CfPtr {
        self.0.as_ptr().cast_const()
    }
}

impl Drop for CfRef {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: `self.0` is an exclusively owned non-null `CFTypeRef` balancing one retain.
        unsafe {
            CFRelease(self.0.as_ptr().cast_const());
        }
    }
}

/// Owned serial GCD `dispatch_queue_t` handle that calls `dispatch_release` on drop.
pub(crate) struct DispatchQueue(NonNull<c_void>);

impl DispatchQueue {
    pub(crate) fn new_serial(label: &CStr) -> Option<Self> {
        #[allow(unsafe_code)]
        // SAFETY: `label` is NUL-terminated; `NULL` selects `DISPATCH_QUEUE_SERIAL`.
        let raw = unsafe { dispatch_queue_create(label.as_ptr(), ptr::null()) };
        NonNull::new(raw).map(Self)
    }

    pub(crate) const fn as_ptr(&self) -> MutPtr {
        self.0.as_ptr()
    }
}

impl Drop for DispatchQueue {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: `self.0` is a valid retained `dispatch_queue_t` owned by this handle.
        unsafe {
            dispatch_release(self.0.as_ptr());
        }
    }
}

#[allow(unsafe_code)]
// SAFETY: GCD queues are thread-safe refcounted objects; releasing from any thread is valid.
unsafe impl Send for DispatchQueue {}

/// Builds a single-element `CFArrayRef` containing `path` as a UTF-8 `CFStringRef`.
pub(crate) fn create_single_path_cf_array(path: &Path) -> Option<CfRef> {
    let bytes = path.as_os_str().as_bytes();
    let len = isize::try_from(bytes.len()).ok()?;
    let null = ptr::null();
    #[allow(unsafe_code)]
    // SAFETY: `bytes.as_ptr()` is valid for `len` bytes; `NULL` uses default CF allocator.
    let cf_str = CfRef::new(unsafe {
        CFStringCreateWithBytes(null, bytes.as_ptr(), len, K_CF_STRING_ENCODING_UTF8, 0)
    })?;
    let val = cf_str.as_ptr();
    #[allow(unsafe_code)]
    // SAFETY: `val` points to 1 valid `CFStringRef`; `kCFTypeArrayCallBacks` retains it.
    CfRef::new(unsafe { CFArrayCreate(null, &raw const val, 1, &raw const kCFTypeArrayCallBacks) })
}
