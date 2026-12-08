use std::io::Write;
use std::path::Path;

use sektor_core::{
    ApfsSnapshotInfo, BloatFinding, FullDiskAccessStatus, ScanTree, SizeUnit, VolumeInfo,
    format_bytes, format_count, format_percent,
};

pub(crate) use crate::analysis_output::{AnalysisMeta, write_diff, write_dupes, write_largest};

use crate::commands::ScanSyncMode;
use crate::json_output;
use crate::table::{
    Align::{Left, Right},
    collect_top_children, fda_label, node_kind_label, summarize_bloat_safety, write_table,
};

pub(crate) fn write_volumes(
    out: &mut impl Write,
    volumes: &[VolumeInfo],
    fda: FullDiskAccessStatus,
    snapshots: &[ApfsSnapshotInfo],
    unit: SizeUnit,
    json: bool,
) -> anyhow::Result<()> {
    if json {
        return json_output::write_volumes_json(out, volumes, fda, snapshots);
    }

    writeln!(out, "Full Disk Access:         {}", fda_label(fda))?;
    writeln!(out, "APFS Local Snapshots (/): {}", snapshots.len())?;
    writeln!(out)?;

    if volumes.is_empty() {
        writeln!(out, "No mounted volumes found.")?;
        return Ok(());
    }

    let headers = ["Volume", "Mount", "FS", "Used", "Free", "Total", "Used%"];
    let alignments = [Left, Left, Left, Right, Right, Right, Right];
    let rows: Vec<Vec<String>> = volumes
        .iter()
        .map(|vol| {
            vec![
                vol.name.clone(),
                vol.mount_point.display().to_string(),
                vol.fs_type.clone(),
                format_bytes(vol.used_bytes, unit),
                format_bytes(vol.available_bytes, unit),
                format_bytes(vol.total_bytes, unit),
                format_percent(vol.used_bytes, vol.total_bytes),
            ]
        })
        .collect();

    write_table(out, &headers, &alignments, &rows)
}

pub(crate) fn write_scan(
    out: &mut impl Write,
    tree: &ScanTree,
    top: usize,
    saved_scan_id: Option<i64>,
    sync_mode: ScanSyncMode,
    unit: SizeUnit,
    json: bool,
) -> anyhow::Result<()> {
    let children = collect_top_children(tree, top);
    if json {
        return json_output::write_scan_json(out, tree, &children, saved_scan_id, sync_mode);
    }

    let s = &tree.stats;
    let fmt = |b| format_bytes(b, unit);
    writeln!(out, "Root:              {}", tree.root_path.display())?;
    writeln!(out, "Physical Size:     {}", fmt(s.total_physical_bytes))?;
    writeln!(out, "Logical Size:      {}", fmt(s.total_logical_bytes))?;
    writeln!(out, "Files:             {}", format_count(s.file_count))?;
    writeln!(out, "Dirs:              {}", format_count(s.dir_count))?;
    writeln!(out, "Duration:          {} ms", s.duration_ms)?;
    let hl_saved = fmt(s.hardlink_saved_bytes);
    let hl_cnt = format_count(s.hardlink_deduped_count);
    writeln!(out, "Hardlinks Saved:   {hl_saved} ({hl_cnt} deduped)")?;
    for (label, val) in [
        ("Hidden Space:", s.hidden_space_bytes),
        ("Purgeable:", s.purgeable_bytes.filter(|&b| b > 0)),
        ("Clone Overlap:", s.clone_overlap_bytes.filter(|&b| b > 0)),
    ] {
        if let Some(bytes) = val {
            writeln!(out, "{label:<19}{}", fmt(bytes))?;
        }
    }
    if s.dataless_file_count > 0 {
        let dl_cnt = format_count(s.dataless_file_count);
        let dl_logi = fmt(s.dataless_logical_bytes);
        let noun = if s.dataless_file_count == 1 {
            "file"
        } else {
            "files"
        };
        writeln!(
            out,
            "Cloud Dataless:    {dl_cnt} {noun} ({dl_logi} logical)"
        )?;
    }
    let perm_denied = format_count(s.permission_denied_count);
    writeln!(out, "Permission Denied: {perm_denied}")?;
    if let Some(scan_id) = saved_scan_id {
        writeln!(out, "Saved Snapshot:    #{scan_id}")?;
    }
    if sync_mode != ScanSyncMode::Full {
        writeln!(out, "Index Sync:        {}", sync_mode.label())?;
    }
    writeln!(out)?;

    if children.is_empty() {
        if top > 0 {
            writeln!(out, "No entries found.")?;
        }
        return Ok(());
    }

    let total_bytes = s.total_physical_bytes;
    let headers = ["Size", "Share%", "Kind", "Category", "Name"];
    let alignments = [Right, Right, Left, Left, Left];
    let rows: Vec<Vec<String>> = children
        .iter()
        .map(|entry| {
            vec![
                format_bytes(entry.physical_size, unit),
                format_percent(entry.physical_size, total_bytes),
                node_kind_label(entry.kind).to_owned(),
                entry.category.label().to_owned(),
                entry.name.clone(),
            ]
        })
        .collect();

    write_table(out, &headers, &alignments, &rows)
}

pub(crate) fn write_bloat(
    out: &mut impl Write,
    root_path: &Path,
    findings: &[BloatFinding],
    top: usize,
    unit: SizeUnit,
    json: bool,
) -> anyhow::Result<()> {
    let sum = summarize_bloat_safety(findings);
    let shown = &findings[..findings.len().min(top)];
    if json {
        return json_output::write_bloat_json(out, root_path, &sum, shown);
    }

    let total = format_bytes(sum.total_bytes, unit);
    let safe = format_bytes(sum.safe_bytes, unit);
    let caution = format_bytes(sum.caution_bytes, unit);
    let review = format_bytes(sum.review_bytes, unit);
    let noun = if sum.total_count == 1 {
        "finding"
    } else {
        "findings"
    };
    writeln!(out, "Root:              {}", root_path.display())?;
    writeln!(
        out,
        "Total Reclaimable: {total} ({} {noun})",
        sum.total_count
    )?;
    writeln!(out, "  Safe:            {safe} ({})", sum.safe_count)?;
    writeln!(out, "  Caution:         {caution} ({})", sum.caution_count)?;
    writeln!(out, "  Review:          {review} ({})", sum.review_count)?;
    writeln!(out)?;

    if findings.is_empty() {
        writeln!(out, "No developer or AI storage bloat detected.")?;
        return Ok(());
    }
    if shown.is_empty() {
        return Ok(());
    }

    let headers = ["Safety", "Size", "Rule", "Relative Path"];
    let alignments = [Left, Right, Left, Left];
    let rows: Vec<Vec<String>> = shown
        .iter()
        .map(|finding| {
            vec![
                finding.safety.label().to_owned(),
                format_bytes(finding.reclaimable_bytes, unit),
                finding.rule_name.clone(),
                finding.relative_path.clone(),
            ]
        })
        .collect();

    write_table(out, &headers, &alignments, &rows)
}
