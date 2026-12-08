use std::io::Write;

use sektor_core::{
    BloatFinding, BloatSafety, FileCategory, FullDiskAccessStatus, NodeKind, ScanTree,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Right,
}

#[derive(Debug, Clone)]
pub(crate) struct ChildEntry {
    pub(crate) name: String,
    pub(crate) kind: NodeKind,
    pub(crate) category: FileCategory,
    pub(crate) physical_size: u64,
    pub(crate) logical_size: u64,
    pub(crate) file_count: u32,
    pub(crate) dir_count: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct BloatSafetySummary {
    pub(crate) total_bytes: u64,
    pub(crate) total_count: usize,
    pub(crate) safe_bytes: u64,
    pub(crate) safe_count: usize,
    pub(crate) caution_bytes: u64,
    pub(crate) caution_count: usize,
    pub(crate) review_bytes: u64,
    pub(crate) review_count: usize,
}

pub(crate) fn collect_top_children(tree: &ScanTree, top: usize) -> Vec<ChildEntry> {
    let mut children: Vec<ChildEntry> = tree
        .child_ids(tree.root_id())
        .filter_map(|id| {
            let node = tree.node(id)?;
            if node.deleted {
                return None;
            }
            Some(ChildEntry {
                name: tree.name(id).to_owned(),
                kind: node.kind,
                category: node.category,
                physical_size: node.physical_size,
                logical_size: node.logical_size,
                file_count: node.file_count,
                dir_count: node.dir_count,
            })
        })
        .collect();

    children.sort_by(|a, b| {
        b.physical_size
            .cmp(&a.physical_size)
            .then_with(|| a.name.cmp(&b.name))
    });
    children.truncate(top);
    children
}

pub(crate) fn summarize_bloat_safety(findings: &[BloatFinding]) -> BloatSafetySummary {
    let mut summary = BloatSafetySummary {
        total_count: findings.len(),
        ..BloatSafetySummary::default()
    };
    for finding in findings {
        summary.total_bytes = summary
            .total_bytes
            .saturating_add(finding.reclaimable_bytes);
        match finding.safety {
            BloatSafety::Safe => {
                summary.safe_bytes = summary.safe_bytes.saturating_add(finding.reclaimable_bytes);
                summary.safe_count += 1;
            }
            BloatSafety::Caution => {
                summary.caution_bytes = summary
                    .caution_bytes
                    .saturating_add(finding.reclaimable_bytes);
                summary.caution_count += 1;
            }
            BloatSafety::Review => {
                summary.review_bytes = summary
                    .review_bytes
                    .saturating_add(finding.reclaimable_bytes);
                summary.review_count += 1;
            }
        }
    }
    summary
}

pub(crate) const fn fda_label(status: FullDiskAccessStatus) -> &'static str {
    match status {
        FullDiskAccessStatus::Granted => "Granted",
        FullDiskAccessStatus::Limited => "Limited",
        FullDiskAccessStatus::NotApplicable => "Not Applicable",
    }
}

pub(crate) const fn node_kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Directory => "dir",
        NodeKind::File => "file",
        NodeKind::Symlink => "symlink",
        NodeKind::Other => "other",
    }
}

pub(crate) fn write_table(
    out: &mut impl Write,
    headers: &[&str],
    alignments: &[Align],
    rows: &[Vec<String>],
) -> anyhow::Result<()> {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (idx, cell) in row.iter().enumerate() {
            if let Some(width) = widths.get_mut(idx) {
                *width = (*width).max(cell.chars().count());
            }
        }
    }

    write_table_row(out, headers, alignments, &widths)?;
    for (idx, &width) in widths.iter().enumerate() {
        if idx > 0 {
            write!(out, "  ")?;
        }
        write!(out, "{}", "-".repeat(width))?;
    }
    writeln!(out)?;

    for row in rows {
        let cells: Vec<&str> = (0..headers.len())
            .map(|idx| row.get(idx).map_or("", String::as_str))
            .collect();
        write_table_row(out, &cells, alignments, &widths)?;
    }

    Ok(())
}

fn write_table_row(
    out: &mut impl Write,
    cells: &[&str],
    alignments: &[Align],
    widths: &[usize],
) -> anyhow::Result<()> {
    let last_idx = cells.len().saturating_sub(1);
    for (idx, &cell) in cells.iter().enumerate() {
        if idx > 0 {
            write!(out, "  ")?;
        }
        let width = widths.get(idx).copied().unwrap_or(0);
        let align = alignments.get(idx).copied().unwrap_or(Align::Left);
        match align {
            Align::Right => write!(out, "{cell:>width$}")?,
            Align::Left if idx == last_idx => write!(out, "{cell}")?,
            Align::Left => write!(out, "{cell:<width$}")?,
        }
    }
    writeln!(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sektor_core::saturating_signed_diff;

    use super::*;
    use crate::commands::default_db_path;

    #[test]
    fn test_saturating_signed_diff_and_labels() {
        assert!(default_db_path().ends_with(Path::new("sektor").join("app.db")));
        assert_eq!(saturating_signed_diff(100, 40), 60);
        assert_eq!(saturating_signed_diff(40, 100), -60);
        assert_eq!(saturating_signed_diff(u64::MAX, 0), i64::MAX);
        assert_eq!(saturating_signed_diff(0, u64::MAX), -i64::MAX);
        assert_eq!(fda_label(FullDiskAccessStatus::Granted), "Granted");
        assert_eq!(fda_label(FullDiskAccessStatus::Limited), "Limited");
        assert_eq!(
            fda_label(FullDiskAccessStatus::NotApplicable),
            "Not Applicable"
        );
        assert_eq!(node_kind_label(NodeKind::Directory), "dir");
        assert_eq!(node_kind_label(NodeKind::File), "file");
        assert_eq!(node_kind_label(NodeKind::Symlink), "symlink");
        assert_eq!(node_kind_label(NodeKind::Other), "other");
    }

    #[test]
    fn test_write_table_alignment_without_trailing_spaces() {
        let mut buf = Vec::new();
        let rows = vec![vec!["12 B".to_owned(), "alpha".to_owned()]];
        write_table(
            &mut buf,
            &["Size", "Name"],
            &[Align::Right, Align::Left],
            &rows,
        )
        .expect("write table");
        let rendered = String::from_utf8(buf).expect("utf8");
        assert_eq!(rendered, "Size  Name\n----  -----\n12 B  alpha\n");
    }
}
