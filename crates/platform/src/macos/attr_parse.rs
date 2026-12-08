//! Pure-safe binary record parser for macOS `getattrlistbulk(2)` and `fs_snapshot_list(2)`.
//!
//! Per Apple's `getattrlist(2)` ABI, attributes inside each record are packed on 4-byte
//! boundaries (including 64-bit fields such as `u64`, `off_t`, and `timespec`). Parsing via
//! slice-checked `from_ne_bytes` avoids unaligned pointer dereferences and requires zero `unsafe`.

use std::mem::size_of;

const _: () = assert!(
    size_of::<libc::timespec>() == 16 && size_of::<libc::time_t>() == 8,
    "macOS 64-bit timespec layout expected"
);
const _: () = assert!(
    size_of::<libc::dev_t>() == 4,
    "macOS 32-bit dev_t layout expected"
);

/// Decoded `attribute_set_t` returned when `ATTR_CMN_RETURNED_ATTRS` is requested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ReturnedAttrs {
    pub commonattr: libc::attrgroup_t,
    pub volattr: libc::attrgroup_t,
    pub dirattr: libc::attrgroup_t,
    pub fileattr: libc::attrgroup_t,
    pub forkattr: libc::attrgroup_t,
}

/// Safe, bounds-checked byte cursor over a single attribute record.
pub(crate) struct AttrCursor<'a> {
    record: &'a [u8],
    pos: usize,
}

impl<'a> AttrCursor<'a> {
    #[must_use]
    pub(crate) const fn new(record: &'a [u8]) -> Self {
        Self { record, pos: 0 }
    }

    pub(crate) fn skip(&mut self, len: usize) -> Option<()> {
        let next = self.pos.checked_add(len)?;
        if next <= self.record.len() {
            self.pos = next;
            Some(())
        } else {
            None
        }
    }

    pub(crate) fn read_u32(&mut self) -> Option<u32> {
        let bytes = self.take_array::<4>()?;
        Some(u32::from_ne_bytes(bytes))
    }

    pub(crate) fn read_i32(&mut self) -> Option<i32> {
        let bytes = self.take_array::<4>()?;
        Some(i32::from_ne_bytes(bytes))
    }

    pub(crate) fn read_u64(&mut self) -> Option<u64> {
        let bytes = self.take_array::<8>()?;
        Some(u64::from_ne_bytes(bytes))
    }

    pub(crate) fn read_i64(&mut self) -> Option<i64> {
        let bytes = self.take_array::<8>()?;
        Some(i64::from_ne_bytes(bytes))
    }

    pub(crate) fn read_returned_attrs(&mut self) -> Option<ReturnedAttrs> {
        Some(ReturnedAttrs {
            commonattr: self.read_u32()?,
            volattr: self.read_u32()?,
            dirattr: self.read_u32()?,
            fileattr: self.read_u32()?,
            forkattr: self.read_u32()?,
        })
    }

    /// Reads an `attrreference_t` (`i32` offset relative to the start of the `attrreference_t`,
    /// `u32` byte length) and decodes the referenced NUL-terminated UTF-8 name.
    pub(crate) fn read_attr_name(&mut self) -> Option<String> {
        let ref_start = self.pos;
        let offset = self.read_i32()?;
        let length = self.read_u32()?;

        let offset_usize = usize::try_from(offset).ok()?;
        let len_usize = usize::try_from(length).ok()?;
        let str_start = ref_start.checked_add(offset_usize)?;
        let str_end = str_start.checked_add(len_usize)?;
        let raw = self.record.get(str_start..str_end)?;
        let nul_trimmed = raw.split(|&b| b == 0).next().unwrap_or(&[]);
        Some(String::from_utf8_lossy(nul_trimmed).into_owned())
    }

    /// Reads a 32-bit `libc::dev_t` (`i32`) and zero-extends it to `u64`.
    pub(crate) fn read_dev_id(&mut self) -> Option<u64> {
        self.read_i32().map(|raw| u64::from(raw.cast_unsigned()))
    }

    /// Reads a 64-bit `libc::timespec` and returns `tv_sec`.
    pub(crate) fn read_timespec_secs(&mut self) -> Option<i64> {
        let tv_sec = self.read_i64()?;
        self.skip(size_of::<libc::timespec>() - size_of::<i64>())?;
        Some(tv_sec)
    }

    fn take_array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let next = self.pos.checked_add(N)?;
        let slice = self.record.get(self.pos..next)?;
        let arr = <[u8; N]>::try_from(slice).ok()?;
        self.pos = next;
        Some(arr)
    }
}

/// Iterates up to `count` length-prefixed records inside `buf`, passing each record's
/// [`AttrCursor`] positioned immediately after the leading `u32` length field.
pub(crate) fn for_each_record(buf: &[u8], count: usize, mut on_record: impl FnMut(AttrCursor<'_>)) {
    let mut offset = 0usize;
    for _ in 0..count {
        let Some(len_slice) = buf.get(offset..offset.saturating_add(4)) else {
            break;
        };
        let Ok(len_bytes) = <[u8; 4]>::try_from(len_slice) else {
            break;
        };
        let Ok(rec_len) = usize::try_from(u32::from_ne_bytes(len_bytes)) else {
            break;
        };
        // Guard against zero-length records (infinite loop) or truncated headers.
        if rec_len < 4 {
            break;
        }
        let Some(rec_end) = offset.checked_add(rec_len) else {
            break;
        };
        let Some(record) = buf.get(offset..rec_end) else {
            break;
        };
        let mut cursor = AttrCursor::new(record);
        if cursor.skip(4).is_some() {
            on_record(cursor);
        }
        offset = rec_end;
    }
}
