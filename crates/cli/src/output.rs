use std::io::Write;
use std::path::Path;

use sektor_core::{
    ApfsSnapshotInfo, BloatFinding, DirDelta, FullDiskAccessStatus, ScanRecord, ScanTree, SizeUnit,
    VolumeInfo, format_bytes, format_count, format_percent, format_signed_delta,
    format_unix_timestamp, saturating_signed_diff,
};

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
    let phys = format_bytes(s.total_physical_bytes, unit);
    let logi = format_bytes(s.total_logical_bytes, unit);
    let hl_saved = format_bytes(s.hardlink_saved_bytes, unit);
    let hl_cnt = format_count(s.hardlink_deduped_count);
    let perm_denied = format_count(s.permission_denied_count);
    writeln!(out, "Root:              {}", tree.root_path.display())?;
    writeln!(out, "Physical Size:     {phys}")?;
    writeln!(out, "Logical Size:      {logi}")?;
    writeln!(out, "Files:             {}", format_count(s.file_count))?;
    writeln!(out, "Dirs:              {}", format_count(s.dir_count))?;
    writeln!(out, "Duration:          {} ms", s.duration_ms)?;
    writeln!(out, "Hardlinks Saved:   {hl_saved} ({hl_cnt} deduped)")?;
    if let Some(hidden) = s.hidden_space_bytes {
        writeln!(out, "Hidden Space:      {}", format_bytes(hidden, unit))?;
    }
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

pub(crate) fn write_diff(
    out: &mut impl Write,
    root_path: &str,
    diff: Option<&(ScanRecord, ScanRecord, Vec<DirDelta>)>,
    top: usize,
    unit: SizeUnit,
    json: bool,
) -> anyhow::Result<()> {
    if json {
        return json_output::write_diff_json(out, root_path, diff, top);
    }

    let Some((prev, latest, deltas)) = diff else {
        writeln!(
            out,
            "No diff available for '{root_path}': fewer than 2 saved snapshots exist."
        )?;
        writeln!(
            out,
            "Run `sektor-cli scan <PATH> --save` at least twice to track directory changes."
        )?;
        return Ok(());
    };

    let total_delta =
        saturating_signed_diff(latest.total_physical_bytes, prev.total_physical_bytes);
    let prev_ts = format_unix_timestamp(prev.scanned_at);
    let latest_ts = format_unix_timestamp(latest.scanned_at);
    let prev_sz = format_bytes(prev.total_physical_bytes, unit);
    let latest_sz = format_bytes(latest.total_physical_bytes, unit);
    writeln!(out, "Root:     {root_path}")?;
    writeln!(out, "Previous: #{} ({prev_ts}) - {prev_sz}", prev.id)?;
    writeln!(out, "Latest:   #{} ({latest_ts}) - {latest_sz}", latest.id)?;
    writeln!(out, "Net:      {}", format_signed_delta(total_delta, unit))?;
    writeln!(out)?;

    if deltas.is_empty() {
        writeln!(out, "No directory size changes between the two snapshots.")?;
        return Ok(());
    }
    let shown = &deltas[..deltas.len().min(top)];
    if shown.is_empty() {
        return Ok(());
    }

    let headers = ["Delta", "Previous", "Current", "Directory"];
    let alignments = [Right, Right, Right, Left];
    let rows: Vec<Vec<String>> = shown
        .iter()
        .map(|delta| {
            vec![
                format_signed_delta(delta.delta_bytes, unit),
                format_bytes(delta.prev_bytes, unit),
                format_bytes(delta.curr_bytes, unit),
                delta.rel_path.clone(),
            ]
        })
        .collect();

    write_table(out, &headers, &alignments, &rows)
}
