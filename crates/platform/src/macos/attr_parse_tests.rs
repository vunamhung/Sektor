//! Unit tests for macOS `getattrlistbulk` record parsing, including `ATTR_CMN_FLAGS` (`SF_DATALESS`).

use sektor_core::NodeKind;

use crate::macos::attr_parse::for_each_record;
use crate::macos::scanner::parse_dir_record;

const SF_DATALESS: u32 = 0x4000_0000;

#[derive(Default)]
struct RecordSpec<'a> {
    name: &'a [u8],
    dev: Option<i32>,
    objtype: Option<u32>,
    modtime_sec: Option<i64>,
    bsd_flags: Option<u32>,
    fileid: Option<u64>,
    link_count: Option<u32>,
    total_size: Option<i64>,
    alloc_size: Option<i64>,
}

fn build_record(spec: &RecordSpec<'_>) -> Vec<u8> {
    let mut commonattr = libc::ATTR_CMN_NAME;
    if spec.dev.is_some() {
        commonattr |= libc::ATTR_CMN_DEVID;
    }
    if spec.objtype.is_some() {
        commonattr |= libc::ATTR_CMN_OBJTYPE;
    }
    if spec.modtime_sec.is_some() {
        commonattr |= libc::ATTR_CMN_MODTIME;
    }
    if spec.bsd_flags.is_some() {
        commonattr |= libc::ATTR_CMN_FLAGS;
    }
    if spec.fileid.is_some() {
        commonattr |= libc::ATTR_CMN_FILEID;
    }

    let mut fileattr = 0u32;
    if spec.link_count.is_some() {
        fileattr |= libc::ATTR_FILE_LINKCOUNT;
    }
    if spec.total_size.is_some() {
        fileattr |= libc::ATTR_FILE_TOTALSIZE;
    }
    if spec.alloc_size.is_some() {
        fileattr |= libc::ATTR_FILE_ALLOCSIZE;
    }

    let mut buf = Vec::new();
    buf.extend_from_slice(&0u32.to_ne_bytes()); // record len placeholder
    buf.extend_from_slice(&commonattr.to_ne_bytes());
    buf.extend_from_slice(&0u32.to_ne_bytes()); // volattr
    buf.extend_from_slice(&0u32.to_ne_bytes()); // dirattr
    buf.extend_from_slice(&fileattr.to_ne_bytes());
    buf.extend_from_slice(&0u32.to_ne_bytes()); // forkattr

    let name_ref_pos = buf.len();
    buf.extend_from_slice(&0i32.to_ne_bytes()); // attr_dataoffset placeholder
    buf.extend_from_slice(&0u32.to_ne_bytes()); // attr_length placeholder

    if let Some(dev) = spec.dev {
        buf.extend_from_slice(&dev.to_ne_bytes());
    }
    if let Some(objtype) = spec.objtype {
        buf.extend_from_slice(&objtype.to_ne_bytes());
    }
    if let Some(sec) = spec.modtime_sec {
        buf.extend_from_slice(&sec.to_ne_bytes());
        buf.extend_from_slice(&0i64.to_ne_bytes()); // tv_nsec
    }
    if let Some(flags) = spec.bsd_flags {
        buf.extend_from_slice(&flags.to_ne_bytes());
    }
    if let Some(fileid) = spec.fileid {
        buf.extend_from_slice(&fileid.to_ne_bytes());
    }
    if let Some(links) = spec.link_count {
        buf.extend_from_slice(&links.to_ne_bytes());
    }
    if let Some(total) = spec.total_size {
        buf.extend_from_slice(&total.to_ne_bytes());
    }
    if let Some(alloc) = spec.alloc_size {
        buf.extend_from_slice(&alloc.to_ne_bytes());
    }

    let name_offset = i32::try_from(buf.len() - name_ref_pos).expect("offset fits i32");
    let name_len = u32::try_from(spec.name.len() + 1).expect("name len fits u32");
    buf[name_ref_pos..name_ref_pos + 4].copy_from_slice(&name_offset.to_ne_bytes());
    buf[name_ref_pos + 4..name_ref_pos + 8].copy_from_slice(&name_len.to_ne_bytes());
    buf.extend_from_slice(spec.name);
    buf.push(0);

    let rec_len = u32::try_from(buf.len()).expect("rec len fits u32");
    buf[0..4].copy_from_slice(&rec_len.to_ne_bytes());
    buf
}

#[test]
fn parse_dir_record_reads_devid_before_objtype_and_falls_back() {
    let neg_dev = -2_147_483_647_i32; // 0x8000_0001 with bit 31 set
    let with_dev = build_record(&RecordSpec {
        name: b"remote.bin",
        dev: Some(neg_dev),
        objtype: Some(1), // VREG
        ..RecordSpec::default()
    });
    let mut parsed = None;
    for_each_record(&with_dev, 1, |c| parsed = parse_dir_record(c, 42));
    let entry = parsed.expect("record with ATTR_CMN_DEVID should parse");
    assert_eq!(entry.name, "remote.bin");
    assert_eq!(entry.dev, u64::from(neg_dev.cast_unsigned()));
    assert_eq!(entry.kind, NodeKind::File);
    assert!(!entry.cloud_dataless);

    let without_dev = build_record(&RecordSpec {
        name: b"sub",
        objtype: Some(2), // VDIR
        ..RecordSpec::default()
    });
    let mut fallback_parsed = None;
    for_each_record(&without_dev, 1, |c| {
        fallback_parsed = parse_dir_record(c, 77);
    });
    let fb = fallback_parsed.expect("record without ATTR_CMN_DEVID should fall back");
    assert_eq!(fb.name, "sub");
    assert_eq!(fb.dev, 77);
    assert_eq!(fb.kind, NodeKind::Directory);
    assert!(!fb.cloud_dataless);
}

#[test]
fn parse_dir_record_decodes_sf_dataless_between_modtime_and_fileid_and_zeroes_physical_size() {
    let dataless_buf = build_record(&RecordSpec {
        name: b"movie.mov",
        dev: Some(0x0100_0004),
        objtype: Some(1), // VREG
        modtime_sec: Some(1_735_000_000),
        bsd_flags: Some(SF_DATALESS | 0x0000_0020),
        fileid: Some(9_876_543_210),
        link_count: Some(1),
        total_size: Some(2_500_000_000),
        alloc_size: Some(2_500_001_792),
    });

    let mut parsed = None;
    for_each_record(&dataless_buf, 1, |c| parsed = parse_dir_record(c, 0));
    let stub = parsed.expect("dataless record should parse");
    assert_eq!(stub.name, "movie.mov");
    assert_eq!(stub.kind, NodeKind::File);
    assert_eq!(stub.modified_epoch, 1_735_000_000);
    assert_eq!(stub.inode, 9_876_543_210);
    assert_eq!(stub.link_count, 1);
    assert_eq!(stub.logical_size, 2_500_000_000);
    assert!(stub.cloud_dataless);
    assert_eq!(
        stub.physical_size, 0,
        "SF_DATALESS stub must report 0 local physical bytes"
    );

    let local_buf = build_record(&RecordSpec {
        name: b"local.mov",
        dev: Some(0x0100_0004),
        objtype: Some(1),
        modtime_sec: Some(1_735_000_001),
        bsd_flags: Some(0x0000_0020),
        fileid: Some(1_234_567_890),
        link_count: Some(2),
        total_size: Some(4096),
        alloc_size: Some(4096),
    });

    let mut local_parsed = None;
    for_each_record(&local_buf, 1, |c| local_parsed = parse_dir_record(c, 0));
    let local = local_parsed.expect("local record should parse");
    assert_eq!(local.name, "local.mov");
    assert_eq!(local.inode, 1_234_567_890);
    assert_eq!(local.link_count, 2);
    assert!(!local.cloud_dataless);
    assert_eq!(local.physical_size, 4096);
    assert_eq!(local.logical_size, 4096);
}
