use std::io::Write;
use std::path::Path;

use sektor_core::{
    ApfsSnapshotInfo, BloatFinding, DirDelta, DuplicateGroup, FileCategory, FullDiskAccessStatus,
    LargestFileEntry, NodeKind, ScanRecord, ScanStats, ScanTree, VolumeInfo, format_percent,
    saturating_signed_diff,
};
use serde::Serialize;

use crate::commands::ScanSyncMode;
use crate::table::{BloatSafetySummary, ChildEntry};

#[derive(Serialize)]
struct VolumesPayload<'a> {
    full_disk_access: FullDiskAccessStatus,
    apfs_snapshot_count: usize,
    apfs_snapshots: &'a [ApfsSnapshotInfo],
    volumes: &'a [VolumeInfo],
}

#[derive(Serialize)]
struct ScanChildPayload<'a> {
    name: &'a str,
    kind: NodeKind,
    category: FileCategory,
    physical_size: u64,
    logical_size: u64,
    share_percent: String,
    file_count: u32,
    dir_count: u32,
}

#[derive(Serialize)]
struct ScanPayload<'a> {
    root_path: String,
    saved_scan_id: Option<i64>,
    sync_mode: &'static str,
    stats: &'a ScanStats,
    top_children: Vec<ScanChildPayload<'a>>,
}

#[derive(Serialize)]
struct BloatSafetyPayload {
    safe_bytes: u64,
    safe_count: usize,
    caution_bytes: u64,
    caution_count: usize,
    review_bytes: u64,
    review_count: usize,
}

#[derive(Serialize)]
struct BloatPayload<'a> {
    root_path: String,
    total_reclaimable_bytes: u64,
    total_findings: usize,
    by_safety: BloatSafetyPayload,
    findings: &'a [BloatFinding],
}

#[derive(Serialize)]
struct DiffPayload<'a> {
    root_path: &'a str,
    has_diff: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
    previous: Option<&'a ScanRecord>,
    latest: Option<&'a ScanRecord>,
    total_delta_bytes: Option<i64>,
    deltas: &'a [DirDelta],
}

#[derive(Serialize)]
struct LargestPayload<'a> {
    root_path: String,
    sync_mode: &'static str,
    min_bytes: u64,
    total_bytes: u64,
    file_count: usize,
    files: &'a [LargestFileEntry],
}

#[derive(Serialize)]
struct DupesPayload<'a> {
    root_path: String,
    sync_mode: &'static str,
    min_bytes: u64,
    group_count: usize,
    duplicate_file_count: usize,
    total_reclaimable_bytes: u64,
    groups: &'a [DuplicateGroup],
}

pub(crate) fn write_volumes_json(
    out: &mut impl Write,
    volumes: &[VolumeInfo],
    fda: FullDiskAccessStatus,
    snapshots: &[ApfsSnapshotInfo],
) -> anyhow::Result<()> {
    let payload = VolumesPayload {
        full_disk_access: fda,
        apfs_snapshot_count: snapshots.len(),
        apfs_snapshots: snapshots,
        volumes,
    };
    write_pretty_json(out, &payload)
}

pub(crate) fn write_scan_json(
    out: &mut impl Write,
    tree: &ScanTree,
    children: &[ChildEntry],
    saved_scan_id: Option<i64>,
    sync_mode: ScanSyncMode,
) -> anyhow::Result<()> {
    let total_bytes = tree.stats.total_physical_bytes;
    let top_children = children
        .iter()
        .map(|entry| ScanChildPayload {
            name: &entry.name,
            kind: entry.kind,
            category: entry.category,
            physical_size: entry.physical_size,
            logical_size: entry.logical_size,
            share_percent: format_percent(entry.physical_size, total_bytes),
            file_count: entry.file_count,
            dir_count: entry.dir_count,
        })
        .collect();

    let payload = ScanPayload {
        root_path: tree.root_path.display().to_string(),
        saved_scan_id,
        sync_mode: sync_mode.as_str(),
        stats: &tree.stats,
        top_children,
    };
    write_pretty_json(out, &payload)
}

pub(crate) fn write_bloat_json(
    out: &mut impl Write,
    root_path: &Path,
    summary: &BloatSafetySummary,
    findings: &[BloatFinding],
) -> anyhow::Result<()> {
    let payload = BloatPayload {
        root_path: root_path.display().to_string(),
        total_reclaimable_bytes: summary.total_bytes,
        total_findings: summary.total_count,
        by_safety: BloatSafetyPayload {
            safe_bytes: summary.safe_bytes,
            safe_count: summary.safe_count,
            caution_bytes: summary.caution_bytes,
            caution_count: summary.caution_count,
            review_bytes: summary.review_bytes,
            review_count: summary.review_count,
        },
        findings,
    };
    write_pretty_json(out, &payload)
}

pub(crate) fn write_diff_json(
    out: &mut impl Write,
    root_path: &str,
    diff: Option<&(ScanRecord, ScanRecord, Vec<DirDelta>)>,
    top: usize,
) -> anyhow::Result<()> {
    let payload = match diff {
        Some((prev, latest, deltas)) => DiffPayload {
            root_path,
            has_diff: true,
            message: None,
            previous: Some(prev),
            latest: Some(latest),
            total_delta_bytes: Some(saturating_signed_diff(
                latest.total_physical_bytes,
                prev.total_physical_bytes,
            )),
            deltas: &deltas[..deltas.len().min(top)],
        },
        None => DiffPayload {
            root_path,
            has_diff: false,
            message: Some("Fewer than 2 saved snapshots exist for this path."),
            previous: None,
            latest: None,
            total_delta_bytes: None,
            deltas: &[],
        },
    };
    write_pretty_json(out, &payload)
}

pub(crate) fn write_largest_json(
    out: &mut impl Write,
    root_path: &Path,
    min_bytes: u64,
    sync_mode: ScanSyncMode,
    files: &[LargestFileEntry],
) -> anyhow::Result<()> {
    let total_bytes = files
        .iter()
        .fold(0u64, |acc, f| acc.saturating_add(f.physical_size));
    let payload = LargestPayload {
        root_path: root_path.display().to_string(),
        sync_mode: sync_mode.as_str(),
        min_bytes,
        total_bytes,
        file_count: files.len(),
        files,
    };
    write_pretty_json(out, &payload)
}

pub(crate) fn write_dupes_json(
    out: &mut impl Write,
    root_path: &Path,
    min_bytes: u64,
    sync_mode: ScanSyncMode,
    groups: &[DuplicateGroup],
) -> anyhow::Result<()> {
    let duplicate_file_count = groups.iter().map(|g| g.files.len()).sum();
    let total_reclaimable_bytes = groups
        .iter()
        .fold(0u64, |acc, g| acc.saturating_add(g.reclaimable_bytes));
    let payload = DupesPayload {
        root_path: root_path.display().to_string(),
        sync_mode: sync_mode.as_str(),
        min_bytes,
        group_count: groups.len(),
        duplicate_file_count,
        total_reclaimable_bytes,
        groups,
    };
    write_pretty_json(out, &payload)
}

fn write_pretty_json<T: Serialize>(out: &mut impl Write, payload: &T) -> anyhow::Result<()> {
    serde_json::to_writer_pretty(&mut *out, payload)?;
    writeln!(out)?;
    Ok(())
}
