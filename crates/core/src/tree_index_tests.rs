use std::path::PathBuf;

use crate::error::CoreError;
use crate::tree::{NodeId, NodeKind, ScanStats, ScanTree};
use crate::tree_index::{IndexMeta, IndexedTree, decode_index, encode_index, fnv1a_64};
use crate::tree_index_wire::STATS_BYTES;
use crate::tree_pack::{RawTreeNode, pack_tree};

fn raw_file(name: &str, phys: u64, logi: u64, kind: NodeKind, dataless: bool) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind,
        physical_size: phys,
        logical_size: logi,
        modified_epoch: 1_700_000_001,
        permission_denied: false,
        cloud_dataless: dataless,
        children: Vec::new(),
    }
}

fn raw_dir(name: &str, denied: bool, children: Vec<RawTreeNode>) -> RawTreeNode {
    RawTreeNode {
        name: name.to_owned(),
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch: 1_700_000_002,
        permission_denied: denied,
        cloud_dataless: false,
        children,
    }
}

fn sample_indexed() -> IndexedTree {
    let root = raw_dir(
        "root",
        false,
        vec![
            raw_dir(
                "videos",
                false,
                vec![
                    raw_file("clip_việt.mp4", 4_096, 3_500, NodeKind::File, false),
                    raw_file("link", 0, 12, NodeKind::Symlink, false),
                ],
            ),
            raw_dir(
                "secret",
                true,
                vec![raw_file("misc", 512, 512, NodeKind::Other, false)],
            ),
            raw_file("main.rs", 2_048, 1_800, NodeKind::File, false),
            raw_file("icloud.mov", 0, 50_000, NodeKind::File, true),
        ],
    );
    let stats = ScanStats {
        permission_denied_count: 1,
        hardlink_deduped_count: 3,
        hardlink_saved_bytes: 12_288,
        duration_ms: 420,
        volume_total_bytes: Some(500_000_000_000),
        volume_free_bytes: None,
        hidden_space_bytes: Some(9_999),
        clone_overlap_bytes: Some(4_096),
        purgeable_bytes: Some(8_192),
        ..ScanStats::default()
    };
    let mut tree = pack_tree(PathBuf::from("/Users/test/workspace"), root, stats);
    let secret_id = tree.find_rel_path("secret").expect("secret dir");
    tree.mark_deleted(secret_id);
    IndexedTree {
        tree,
        meta: IndexMeta {
            saved_at_epoch: 1_735_000_123,
            fsevent_id: 987_654_321,
            stream_uuid: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        },
    }
}

fn reseal(mut payload: Vec<u8>) -> Vec<u8> {
    let checksum = fnv1a_64(&payload);
    payload.extend_from_slice(&checksum.to_le_bytes());
    payload
}

fn node_table_offset(tree: &ScanTree) -> usize {
    let root_len = tree.root_path.to_string_lossy().len();
    // 4 magic + 4 version + 8 saved + 8 fsevent + 16 uuid + 4 root_len + root + STATS_BYTES + 4 node_count
    40 + 4 + root_len + STATS_BYTES + 4
}

fn assert_storage_err(res: Result<IndexedTree, CoreError>, needle: &str) {
    match res {
        Err(CoreError::Storage(msg)) => {
            assert!(
                msg.contains(needle),
                "expected storage error containing '{needle}', got '{msg}'"
            );
        }
        other => panic!("expected CoreError::Storage('{needle}'), got {other:?}"),
    }
}

#[test]
fn test_encode_decode_roundtrip_preserves_all_fields() {
    let original = sample_indexed();
    let encoded = encode_index(&original);
    let expected_len = node_table_offset(&original.tree)
        + original.tree.nodes.len() * 52
        + 4
        + original.tree.names.len()
        + 8;
    assert_eq!(STATS_BYTES, 125);
    assert_eq!(encoded.len(), expected_len);
    let decoded = decode_index(&encoded).expect("valid index must decode");

    assert_eq!(decoded.meta, original.meta);
    assert_eq!(decoded.tree.root_path, original.tree.root_path);
    assert_eq!(decoded.tree.stats, original.tree.stats);
    let s = &decoded.tree.stats;
    assert_eq!(
        (s.dataless_file_count, s.dataless_logical_bytes),
        (1, 50_000)
    );
    assert_eq!(
        (s.clone_overlap_bytes, s.purgeable_bytes),
        (Some(4_096), Some(8_192))
    );
    assert_eq!(decoded.tree.names, original.tree.names);
    assert_eq!(decoded.tree.nodes, original.tree.nodes);

    let clip = decoded
        .tree
        .find_rel_path("videos/clip_việt.mp4")
        .expect("utf8 clip");
    assert_eq!(decoded.tree.name(clip), "clip_việt.mp4");
    assert!(decoded.tree.nodes.iter().any(|n| n.deleted));
    assert!(decoded.tree.nodes.iter().any(|n| n.permission_denied));
    assert!(decoded.tree.nodes.iter().any(|n| n.cloud_dataless));
}

#[test]
fn test_decode_rejects_corrupt_checksum_and_truncated_payload() {
    let encoded = encode_index(&sample_indexed());

    let mut bad_body = encoded.clone();
    bad_body[20] ^= 0x5A;
    assert_storage_err(decode_index(&bad_body), "checksum");

    let mut bad_tail = encoded.clone();
    let last = bad_tail.len() - 1;
    bad_tail[last] ^= 0x01;
    assert_storage_err(decode_index(&bad_tail), "checksum");

    assert_storage_err(decode_index(&[]), "short");
    assert_storage_err(decode_index(&encoded[..10]), "short");
    assert_storage_err(decode_index(&encoded[..encoded.len() / 2]), "checksum");

    let truncated_resealed = reseal(encoded[..50].to_vec());
    assert_storage_err(decode_index(&truncated_resealed), "unexpected end");
}

#[test]
fn test_decode_rejects_bad_magic_and_version() {
    let encoded = encode_index(&sample_indexed());

    let mut bad_magic = encoded.clone();
    bad_magic[0..4].copy_from_slice(b"NOPE");
    assert_storage_err(decode_index(&bad_magic), "magic");

    for bad in [1u32, 3u32] {
        let mut bad_ver = encoded[..encoded.len() - 8].to_vec();
        bad_ver[4..8].copy_from_slice(&bad.to_le_bytes());
        assert_storage_err(decode_index(&reseal(bad_ver)), "version");
    }
}

#[test]
fn test_decode_rejects_out_of_bounds_children_parent_and_names() {
    let indexed = sample_indexed();
    let encoded = encode_index(&indexed);
    let base_payload = encoded[..encoded.len() - 8].to_vec();
    let table_off = node_table_offset(&indexed.tree);

    // Corrupt root children_len to exceed node_count.
    let mut bad_children = base_payload.clone();
    bad_children[table_off + 8..table_off + 12].copy_from_slice(&999u32.to_le_bytes());
    assert_storage_err(decode_index(&reseal(bad_children)), "children range");

    // Corrupt root children_start + children_len to overflow u32.
    let mut overflow_children = base_payload.clone();
    overflow_children[table_off + 4..table_off + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    overflow_children[table_off + 8..table_off + 12].copy_from_slice(&2u32.to_le_bytes());
    assert_storage_err(decode_index(&reseal(overflow_children)), "overflow");

    // Corrupt second node parent to point past node_count.
    let mut bad_parent = base_payload.clone();
    bad_parent[table_off + 52..table_off + 56].copy_from_slice(&999u32.to_le_bytes());
    assert_storage_err(decode_index(&reseal(bad_parent)), "parent");

    // Corrupt root name_len to exceed names buffer.
    let mut bad_name_len = base_payload.clone();
    bad_name_len[table_off + 16..table_off + 18].copy_from_slice(&9_999u16.to_le_bytes());
    assert_storage_err(decode_index(&reseal(bad_name_len)), "name slice");

    // Point a node name_offset into the middle of a multi-byte UTF-8 sequence ("ệ").
    let clip_id = indexed
        .tree
        .find_rel_path("videos/clip_việt.mp4")
        .expect("clip");
    let clip_node = indexed.tree.node(clip_id).expect("clip node");
    let mid_utf8 = clip_node.name_offset + 8; // inside 'ệ' in "clip_việt.mp4"
    let rec_off = table_off + (clip_id.0 as usize) * 52;
    let mut bad_utf8_boundary = base_payload;
    bad_utf8_boundary[rec_off + 12..rec_off + 16].copy_from_slice(&mid_utf8.to_le_bytes());
    bad_utf8_boundary[rec_off + 16..rec_off + 18].copy_from_slice(&2u16.to_le_bytes());
    assert_storage_err(decode_index(&reseal(bad_utf8_boundary)), "name slice");
}

#[test]
fn test_decode_rejects_empty_node_table_and_invalid_option_tag() {
    let indexed = sample_indexed();
    let encoded = encode_index(&indexed);
    let base_payload = encoded[..encoded.len() - 8].to_vec();
    let table_off = node_table_offset(&indexed.tree);

    // Zero node_count + empty names.
    let mut empty_nodes = base_payload[..table_off - 4].to_vec();
    empty_nodes.extend_from_slice(&0u32.to_le_bytes());
    empty_nodes.extend_from_slice(&0u32.to_le_bytes());
    assert_storage_err(decode_index(&reseal(empty_nodes)), "no root node");

    // Invalid Option<u64> tag (2) in volume_total_bytes (5 * 9 = 45 bytes before node_count).
    let mut bad_tag = base_payload.clone();
    let opt_tag_off = table_off - 4 - 45;
    bad_tag[opt_tag_off] = 2;
    assert_storage_err(decode_index(&reseal(bad_tag)), "option tag");

    for (flags, needle) in [(15u16 << 2, "category"), (1u16 << 9, "reserved")] {
        let mut bad = base_payload.clone();
        bad[table_off + 18..table_off + 20].copy_from_slice(&flags.to_le_bytes());
        assert_storage_err(decode_index(&reseal(bad)), needle);
    }

    let ok = decode_index(&encoded).expect("valid");
    assert_eq!(ok.tree.node(NodeId(0)).and_then(|n| n.parent), None);
}
