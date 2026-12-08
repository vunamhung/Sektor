use crate::category::FileCategory;
use crate::error::CoreError;
use crate::tree::{FileNode, NodeId, NodeKind, ScanStats};

pub(crate) const NODE_RECORD_BYTES: usize = 52;
pub(crate) const STATS_BYTES: usize = 10 * 8 + 5 * 9;

pub(crate) fn storage_err(msg: &str) -> CoreError {
    CoreError::Storage(msg.to_owned())
}

pub(crate) fn write_stats(stats: &ScanStats, out: &mut Vec<u8>) {
    for val in [
        stats.total_physical_bytes,
        stats.total_logical_bytes,
        stats.file_count,
        stats.dir_count,
        stats.permission_denied_count,
        stats.hardlink_deduped_count,
        stats.hardlink_saved_bytes,
        stats.duration_ms,
        stats.dataless_file_count,
        stats.dataless_logical_bytes,
    ] {
        out.extend_from_slice(&val.to_le_bytes());
    }
    write_opt_u64(stats.volume_total_bytes, out);
    write_opt_u64(stats.volume_free_bytes, out);
    write_opt_u64(stats.hidden_space_bytes, out);
    write_opt_u64(stats.clone_overlap_bytes, out);
    write_opt_u64(stats.purgeable_bytes, out);
}

pub(crate) fn read_stats(r: &mut Reader<'_>) -> Result<ScanStats, CoreError> {
    Ok(ScanStats {
        total_physical_bytes: r.read_u64()?,
        total_logical_bytes: r.read_u64()?,
        file_count: r.read_u64()?,
        dir_count: r.read_u64()?,
        permission_denied_count: r.read_u64()?,
        hardlink_deduped_count: r.read_u64()?,
        hardlink_saved_bytes: r.read_u64()?,
        duration_ms: r.read_u64()?,
        dataless_file_count: r.read_u64()?,
        dataless_logical_bytes: r.read_u64()?,
        volume_total_bytes: r.read_opt_u64()?,
        volume_free_bytes: r.read_opt_u64()?,
        hidden_space_bytes: r.read_opt_u64()?,
        clone_overlap_bytes: r.read_opt_u64()?,
        purgeable_bytes: r.read_opt_u64()?,
    })
}

fn write_opt_u64(value: Option<u64>, out: &mut Vec<u8>) {
    if let Some(v) = value {
        out.push(1);
        out.extend_from_slice(&v.to_le_bytes());
    } else {
        out.push(0);
        out.extend_from_slice(&0u64.to_le_bytes());
    }
}

pub(crate) fn write_node(node: &FileNode, out: &mut Vec<u8>) {
    let parent = node.parent.map_or(u32::MAX, |p| p.0);
    out.extend_from_slice(&parent.to_le_bytes());
    out.extend_from_slice(&node.children_start.to_le_bytes());
    out.extend_from_slice(&node.children_len.to_le_bytes());
    out.extend_from_slice(&node.name_offset.to_le_bytes());
    out.extend_from_slice(&node.name_len.to_le_bytes());
    out.extend_from_slice(&encode_flags(node).to_le_bytes());
    out.extend_from_slice(&node.physical_size.to_le_bytes());
    out.extend_from_slice(&node.logical_size.to_le_bytes());
    out.extend_from_slice(&node.file_count.to_le_bytes());
    out.extend_from_slice(&node.dir_count.to_le_bytes());
    out.extend_from_slice(&node.modified_epoch.to_le_bytes());
}

pub(crate) fn read_node(r: &mut Reader<'_>) -> Result<FileNode, CoreError> {
    let parent_raw = r.read_u32()?;
    let parent = (parent_raw != u32::MAX).then_some(NodeId(parent_raw));
    let children_start = r.read_u32()?;
    let children_len = r.read_u32()?;
    let name_offset = r.read_u32()?;
    let name_len = r.read_u16()?;
    let flags = decode_flags(r.read_u16()?)?;
    Ok(FileNode {
        parent,
        children_start,
        children_len,
        name_offset,
        name_len,
        physical_size: r.read_u64()?,
        logical_size: r.read_u64()?,
        file_count: r.read_u32()?,
        dir_count: r.read_u32()?,
        modified_epoch: r.read_i64()?,
        kind: flags.kind,
        category: flags.category,
        permission_denied: flags.permission_denied,
        deleted: flags.deleted,
        cloud_dataless: flags.cloud_dataless,
    })
}

struct DecodedFlags {
    kind: NodeKind,
    category: FileCategory,
    permission_denied: bool,
    deleted: bool,
    cloud_dataless: bool,
}

const fn encode_flags(node: &FileNode) -> u16 {
    let kind: u16 = match node.kind {
        NodeKind::Directory => 0,
        NodeKind::File => 1,
        NodeKind::Symlink => 2,
        NodeKind::Other => 3,
    };
    let cat: u16 = match node.category {
        FileCategory::Code => 0,
        FileCategory::Media => 1,
        FileCategory::Archives => 2,
        FileCategory::Apps => 3,
        FileCategory::Caches => 4,
        FileCategory::AiData => 5,
        FileCategory::System => 6,
        FileCategory::Other => 7,
    };
    let perm = if node.permission_denied { 1 << 6 } else { 0 };
    let del = if node.deleted { 1 << 7 } else { 0 };
    let dataless = if node.cloud_dataless { 1 << 8 } else { 0 };
    kind | (cat << 2) | perm | del | dataless
}

fn decode_flags(flags: u16) -> Result<DecodedFlags, CoreError> {
    if (flags >> 9) != 0 {
        return Err(storage_err("invalid reserved node flags"));
    }
    let kind = match flags & 0b11 {
        0 => NodeKind::Directory,
        1 => NodeKind::File,
        2 => NodeKind::Symlink,
        _ => NodeKind::Other,
    };
    let category = match (flags >> 2) & 0b1111 {
        0 => FileCategory::Code,
        1 => FileCategory::Media,
        2 => FileCategory::Archives,
        3 => FileCategory::Apps,
        4 => FileCategory::Caches,
        5 => FileCategory::AiData,
        6 => FileCategory::System,
        7 => FileCategory::Other,
        _ => return Err(storage_err("invalid node category")),
    };
    Ok(DecodedFlags {
        kind,
        category,
        permission_denied: (flags & (1 << 6)) != 0,
        deleted: (flags & (1 << 7)) != 0,
        cloud_dataless: (flags & (1 << 8)) != 0,
    })
}

pub(crate) struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub(crate) const fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub(crate) fn read_slice(&mut self, len: usize) -> Result<&'a [u8], CoreError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| storage_err("index read offset overflow"))?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or_else(|| storage_err("unexpected end of index"))?;
        self.pos = end;
        Ok(slice)
    }

    pub(crate) fn read_array<const N: usize>(&mut self) -> Result<[u8; N], CoreError> {
        self.read_slice(N)?
            .try_into()
            .map_err(|_| storage_err("unexpected end of index"))
    }

    pub(crate) fn read_u16(&mut self) -> Result<u16, CoreError> {
        Ok(u16::from_le_bytes(self.read_array::<2>()?))
    }

    pub(crate) fn read_u32(&mut self) -> Result<u32, CoreError> {
        Ok(u32::from_le_bytes(self.read_array::<4>()?))
    }

    pub(crate) fn read_u64(&mut self) -> Result<u64, CoreError> {
        Ok(u64::from_le_bytes(self.read_array::<8>()?))
    }

    pub(crate) fn read_i64(&mut self) -> Result<i64, CoreError> {
        Ok(i64::from_le_bytes(self.read_array::<8>()?))
    }

    pub(crate) fn read_opt_u64(&mut self) -> Result<Option<u64>, CoreError> {
        let [tag] = self.read_array::<1>()?;
        let val = self.read_u64()?;
        match tag {
            0 => Ok(None),
            1 => Ok(Some(val)),
            _ => Err(storage_err("invalid option tag in index stats")),
        }
    }

    pub(crate) fn read_len_prefixed(&mut self) -> Result<&'a [u8], CoreError> {
        let len = self.read_u32()? as usize;
        self.read_slice(len)
    }
}
