use std::path::{Path, PathBuf};

use rayon::prelude::*;
use sektor_core::{CoreError, NodeKind, RawTreeNode};
use sektor_platform::{is_permission_error, read_dir_entries};

use crate::scanner_context::{PROGRESS_SCALE, WalkContext};

const CANCEL_CHECK_MASK: usize = 1023;

struct DirTarget {
    path: PathBuf,
    name: String,
    modified_epoch: i64,
    in_firmlink: bool,
    weight: u64,
}

pub(crate) fn walk_root(
    ctx: &WalkContext<'_>,
    root_path: &Path,
    modified_epoch: i64,
) -> Result<RawTreeNode, CoreError> {
    let name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| root_path.to_string_lossy().into_owned());
    let target = DirTarget {
        path: root_path.to_path_buf(),
        name,
        modified_epoch,
        in_firmlink: false,
        weight: PROGRESS_SCALE,
    };
    walk_dir(ctx, target, true)?
        .ok_or_else(|| CoreError::Scan(format!("failed to scan root {}", root_path.display())))
}

pub(crate) fn walk_subtree(
    ctx: &WalkContext<'_>,
    path: &Path,
    name: String,
    modified_epoch: i64,
    in_firmlink: bool,
) -> Result<Option<RawTreeNode>, CoreError> {
    let target = DirTarget {
        path: path.to_path_buf(),
        name,
        modified_epoch,
        in_firmlink,
        weight: 0,
    };
    walk_dir(ctx, target, false)
}

fn walk_dir(
    ctx: &WalkContext<'_>,
    target: DirTarget,
    is_root: bool,
) -> Result<Option<RawTreeNode>, CoreError> {
    if ctx.is_canceled() {
        return Err(CoreError::Canceled);
    }

    let entries = match read_dir_entries(&target.path) {
        Ok(entries) => entries,
        Err(err) if is_root => return Err(err),
        Err(err) if is_permission_error(&err) => {
            ctx.record_permission_denied_dir();
            ctx.complete_weight(target.weight);
            return Ok(Some(dir_node(
                target.name,
                target.modified_epoch,
                true,
                Vec::new(),
            )));
        }
        Err(err) => {
            tracing::debug!(path = %target.path.display(), error = %err, "skipping unreadable dir");
            ctx.complete_weight(target.weight);
            return Ok(Some(dir_node(
                target.name,
                target.modified_epoch,
                false,
                Vec::new(),
            )));
        }
    };

    if !is_root
        && !entries.is_empty()
        && entries
            .iter()
            .all(|e| !ctx.allows_entry_dev(&target.path, e.dev, target.in_firmlink))
    {
        ctx.complete_weight(target.weight);
        return Ok(None);
    }

    ctx.record_dir(&target.path);

    let mut children = Vec::with_capacity(entries.len());
    let mut subdirs = Vec::new();
    for (idx, entry) in entries.into_iter().enumerate() {
        if (idx & CANCEL_CHECK_MASK) == 0 {
            if ctx.is_canceled() {
                return Err(CoreError::Canceled);
            }
            if idx > 0 {
                ctx.maybe_emit_progress(&target.path);
            }
        }
        if entry.kind == NodeKind::Directory {
            let child_path = target.path.join(&entry.name);
            let (descend, next_fw) = ctx.should_descend(&child_path, entry.dev, target.in_firmlink);
            if descend {
                subdirs.push(DirTarget {
                    path: child_path,
                    name: entry.name,
                    modified_epoch: entry.modified_epoch,
                    in_firmlink: next_fw,
                    weight: 0,
                });
            }
        } else {
            children.push(ctx.record_leaf(entry));
        }
    }

    if subdirs.is_empty() {
        ctx.complete_weight(target.weight);
        ctx.maybe_emit_progress(&target.path);
    } else if subdirs.len() == 1 {
        if let Some(mut single) = subdirs.into_iter().next() {
            single.weight = target.weight;
            if let Some(node) = walk_dir(ctx, single, false)? {
                children.push(node);
            }
        }
    } else {
        distribute_weights(&mut subdirs, target.weight);
        let sub_nodes = subdirs
            .into_par_iter()
            .map(|sub| walk_dir(ctx, sub, false))
            .collect::<Result<Vec<_>, _>>()?;
        children.extend(sub_nodes.into_iter().flatten());
    }

    Ok(Some(dir_node(
        target.name,
        target.modified_epoch,
        false,
        children,
    )))
}

fn distribute_weights(subdirs: &mut [DirTarget], total: u64) {
    let count = u64::try_from(subdirs.len()).unwrap_or(u64::MAX).max(1);
    let base = total / count;
    let rem = total % count;
    for (idx, sub) in subdirs.iter_mut().enumerate() {
        let extra = u64::from(u64::try_from(idx).unwrap_or(u64::MAX) < rem);
        sub.weight = base + extra;
    }
}

const fn dir_node(
    name: String,
    modified_epoch: i64,
    permission_denied: bool,
    children: Vec<RawTreeNode>,
) -> RawTreeNode {
    RawTreeNode {
        name,
        kind: NodeKind::Directory,
        physical_size: 0,
        logical_size: 0,
        modified_epoch,
        permission_denied,
        cloud_dataless: false,
        children,
    }
}
