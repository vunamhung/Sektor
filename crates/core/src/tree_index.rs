use std::path::PathBuf;

use crate::error::CoreError;
use crate::tree::{FileNode, ScanTree};
use crate::tree_index_wire::{
    NODE_RECORD_BYTES, Reader, STATS_BYTES, read_node, read_stats, storage_err, write_node,
    write_stats,
};

const MAGIC: [u8; 4] = *b"SKTR";
const VERSION: u32 = 2;
const CHECKSUM_BYTES: usize = 8;
const MIN_HEADER_BYTES: usize = 4 + 4 + CHECKSUM_BYTES;
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// Metadata persisted alongside a compact binary [`ScanTree`] index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexMeta {
    pub saved_at_epoch: i64,
    pub fsevent_id: u64,
    pub stream_uuid: [u8; 16],
}

/// Packed [`ScanTree`] bundled with persistence metadata for binary indexing.
#[derive(Debug, Clone)]
pub struct IndexedTree {
    pub tree: ScanTree,
    pub meta: IndexMeta,
}

/// Serializes an [`IndexedTree`] into the compact little-endian `SKTR` v2 binary format.
#[must_use]
pub fn encode_index(indexed: &IndexedTree) -> Vec<u8> {
    encode_index_parts(&indexed.tree, indexed.meta)
}

/// Serializes a borrowed [`ScanTree`] and [`IndexMeta`] without cloning the arena.
#[must_use]
pub fn encode_index_parts(tree: &ScanTree, meta: IndexMeta) -> Vec<u8> {
    let root_lossy = tree.root_path.to_string_lossy();
    let root_len = u32::try_from(root_lossy.len()).unwrap_or(u32::MAX);
    let root_bytes = &root_lossy.as_bytes()[..root_len as usize];
    let node_count = u32::try_from(tree.nodes.len()).unwrap_or(u32::MAX);
    let names_len = u32::try_from(tree.names.len()).unwrap_or(u32::MAX);
    let names_bytes = &tree.names.as_bytes()[..names_len as usize];

    let cap = 40
        + 4
        + root_bytes.len()
        + STATS_BYTES
        + 4
        + (node_count as usize).saturating_mul(NODE_RECORD_BYTES)
        + 4
        + names_bytes.len()
        + CHECKSUM_BYTES;
    let mut out = Vec::with_capacity(cap);

    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&meta.saved_at_epoch.to_le_bytes());
    out.extend_from_slice(&meta.fsevent_id.to_le_bytes());
    out.extend_from_slice(&meta.stream_uuid);
    out.extend_from_slice(&root_len.to_le_bytes());
    out.extend_from_slice(root_bytes);

    write_stats(&tree.stats, &mut out);

    out.extend_from_slice(&node_count.to_le_bytes());
    for node in &tree.nodes[..node_count as usize] {
        write_node(node, &mut out);
    }
    out.extend_from_slice(&names_len.to_le_bytes());
    out.extend_from_slice(names_bytes);

    let checksum = fnv1a_64(&out);
    out.extend_from_slice(&checksum.to_le_bytes());
    out
}

/// Decodes and validates a compact `SKTR` v2 binary index into an [`IndexedTree`].
pub fn decode_index(bytes: &[u8]) -> Result<IndexedTree, CoreError> {
    if bytes.len() < MIN_HEADER_BYTES {
        return Err(storage_err("index payload too short"));
    }
    let (payload, checksum_tail) = bytes.split_at(bytes.len() - CHECKSUM_BYTES);
    let mut r = Reader::new(payload);
    if r.read_array::<4>()? != MAGIC {
        return Err(storage_err("invalid index magic"));
    }
    let version = r.read_u32()?;
    if version != VERSION {
        return Err(storage_err(&format!(
            "unsupported index version: {version}"
        )));
    }
    let expected = u64::from_le_bytes(
        checksum_tail
            .try_into()
            .map_err(|_| storage_err("missing trailing checksum"))?,
    );
    if fnv1a_64(payload) != expected {
        return Err(storage_err("index checksum mismatch"));
    }

    let meta = IndexMeta {
        saved_at_epoch: r.read_i64()?,
        fsevent_id: r.read_u64()?,
        stream_uuid: r.read_array::<16>()?,
    };
    let root_str = std::str::from_utf8(r.read_len_prefixed()?)
        .map_err(|_| storage_err("root path is not valid UTF-8"))?;
    let root_path = PathBuf::from(root_str);
    let stats = read_stats(&mut r)?;

    let node_count = r.read_u32()?;
    if node_count == 0 {
        return Err(storage_err("index contains no root node"));
    }
    let nodes_bytes = (node_count as usize)
        .checked_mul(NODE_RECORD_BYTES)
        .ok_or_else(|| storage_err("node table size overflow"))?;
    if nodes_bytes > r.remaining() {
        return Err(storage_err("truncated node table"));
    }
    let mut nodes = Vec::with_capacity(node_count as usize);
    for _ in 0..node_count {
        nodes.push(read_node(&mut r)?);
    }
    let names = std::str::from_utf8(r.read_len_prefixed()?)
        .map_err(|_| storage_err("names buffer is not valid UTF-8"))?
        .to_owned();
    if r.remaining() != 0 {
        return Err(storage_err("unexpected trailing bytes in index"));
    }

    validate_nodes(&nodes, &names)?;
    Ok(IndexedTree {
        tree: ScanTree {
            root_path,
            nodes,
            names,
            stats,
        },
        meta,
    })
}

fn validate_nodes(nodes: &[FileNode], names: &str) -> Result<(), CoreError> {
    let count = u32::try_from(nodes.len()).map_err(|_| storage_err("node count exceeds u32"))?;
    if nodes[0].parent.is_some() {
        return Err(storage_err("root node must not have a parent"));
    }
    for (idx, node) in nodes.iter().enumerate() {
        if let Some(pid) = node.parent
            && pid.0 as usize >= idx
        {
            return Err(storage_err("node parent index out of bounds or cyclic"));
        }
        let child_end = node
            .children_start
            .checked_add(node.children_len)
            .ok_or_else(|| storage_err("node children range overflow"))?;
        if child_end > count {
            return Err(storage_err("node children range out of bounds"));
        }
        if node.children_len > 0 && node.children_start == 0 {
            return Err(storage_err("root node cannot appear in children range"));
        }
        let name_start = node.name_offset as usize;
        let name_end = name_start
            .checked_add(usize::from(node.name_len))
            .ok_or_else(|| storage_err("node name range overflow"))?;
        if names.get(name_start..name_end).is_none() {
            return Err(storage_err(
                "node name slice out of bounds or invalid UTF-8 boundary",
            ));
        }
    }
    Ok(())
}

pub(crate) fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}
