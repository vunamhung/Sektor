use std::io::Write;
use std::path::Path;

use sektor_core::{
    DirDelta, DuplicateGroup, LargestFileEntry, ScanRecord, SizeUnit, format_bytes, format_count,
    format_signed_delta, format_unix_timestamp, saturating_signed_diff,
};

use crate::commands::ScanSyncMode;
use crate::json_output;
use crate::table::{
    Align::{Left, Right},
    write_table,
};

/// Formatting metadata shared by `largest` and `dupes` report writers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AnalysisMeta<'a> {
    pub(crate) root_path: &'a Path,
    pub(crate) min_bytes: u64,
    pub(crate) top: usize,
    pub(crate) sync_mode: ScanSyncMode,
    pub(crate) unit: SizeUnit,
    pub(crate) json: bool,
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

pub(crate) fn write_largest(
    out: &mut impl Write,
    meta: &AnalysisMeta<'_>,
    entries: &[LargestFileEntry],
) -> anyhow::Result<()> {
    if meta.json {
        return json_output::write_largest_json(
            out,
            meta.root_path,
            meta.min_bytes,
            meta.sync_mode,
            entries,
        );
    }

    let threshold = format_bytes(meta.min_bytes, meta.unit);
    let total_bytes = entries
        .iter()
        .fold(0u64, |acc, entry| acc.saturating_add(entry.physical_size));
    let total = format_bytes(total_bytes, meta.unit);
    let noun = if entries.len() == 1 { "file" } else { "files" };
    writeln!(out, "Root:        {}", meta.root_path.display())?;
    writeln!(out, "Threshold:   >= {threshold}")?;
    writeln!(
        out,
        "Matched:     {} {noun} ({total})",
        format_count(entries.len() as u64)
    )?;
    if meta.sync_mode != ScanSyncMode::Full {
        writeln!(out, "Index Sync:  {}", meta.sync_mode.label())?;
    }
    writeln!(out)?;

    if entries.is_empty() {
        if meta.top > 0 {
            writeln!(
                out,
                "No locally-resident files at or above {threshold} found."
            )?;
        }
        return Ok(());
    }

    let headers = ["Size", "Category", "Modified", "Relative Path"];
    let alignments = [Right, Left, Left, Left];
    let rows: Vec<Vec<String>> = entries
        .iter()
        .map(|entry| {
            vec![
                format_bytes(entry.physical_size, meta.unit),
                entry.category.label().to_owned(),
                format_unix_timestamp(entry.modified_epoch),
                entry.relative_path.clone(),
            ]
        })
        .collect();

    write_table(out, &headers, &alignments, &rows)
}

pub(crate) fn write_dupes(
    out: &mut impl Write,
    meta: &AnalysisMeta<'_>,
    groups: &[DuplicateGroup],
) -> anyhow::Result<()> {
    if meta.json {
        return json_output::write_dupes_json(
            out,
            meta.root_path,
            meta.min_bytes,
            meta.sync_mode,
            groups,
        );
    }

    let threshold = format_bytes(meta.min_bytes, meta.unit);
    let total_reclaimable = groups
        .iter()
        .fold(0u64, |acc, g| acc.saturating_add(g.reclaimable_bytes));
    let file_count: usize = groups.iter().map(|g| g.files.len()).sum();
    let file_noun = if file_count == 1 { "file" } else { "files" };
    writeln!(out, "Root:              {}", meta.root_path.display())?;
    writeln!(out, "Threshold:         >= {threshold}")?;
    writeln!(
        out,
        "Duplicate Groups:  {} ({} {file_noun})",
        format_count(groups.len() as u64),
        format_count(file_count as u64)
    )?;
    writeln!(
        out,
        "Reclaimable:       {}",
        format_bytes(total_reclaimable, meta.unit)
    )?;
    if meta.sync_mode != ScanSyncMode::Full {
        writeln!(out, "Index Sync:        {}", meta.sync_mode.label())?;
    }
    writeln!(out)?;

    if groups.is_empty() {
        if meta.top > 0 {
            writeln!(out, "No duplicate files at or above {threshold} found.")?;
        }
        return Ok(());
    }

    let headers = [
        "Group",
        "Copies",
        "File Size",
        "Reclaimable",
        "Relative Path",
    ];
    let alignments = [Left, Right, Right, Right, Left];
    let mut rows = Vec::with_capacity(file_count);
    for (idx, group) in groups.iter().enumerate() {
        for (file_idx, file) in group.files.iter().enumerate() {
            if file_idx == 0 {
                rows.push(vec![
                    format!("#{}", idx + 1),
                    group.files.len().to_string(),
                    format_bytes(group.size_bytes, meta.unit),
                    format_bytes(group.reclaimable_bytes, meta.unit),
                    file.relative_path.clone(),
                ]);
            } else {
                rows.push(vec![
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    file.relative_path.clone(),
                ]);
            }
        }
    }

    write_table(out, &headers, &alignments, &rows)
}
