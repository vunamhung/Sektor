use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::UNIX_EPOCH;

use sektor_core::{CoreError, DirPatch, FileNode, NodeId, NodeKind, RawTreeNode, ScanTree};
use sektor_platform::{DirEntryMeta, is_permission_error, read_dir_entries};

use crate::scanner::build_scan_pool;
use crate::scanner_context::WalkContext;
use crate::scanner_walker::walk_subtree;

pub(crate) fn build_dir_patches(
    old: &ScanTree,
    targets: &[(NodeId, PathBuf, bool)],
) -> Result<(HashMap<NodeId, DirPatch>, usize), CoreError> {
    let cancel = AtomicBool::new(false);
    let ctx = WalkContext::new(&old.root_path, &cancel, None);
    let mut pool: Option<rayon::ThreadPool> = None;
    let mut patches: HashMap<NodeId, DirPatch> = HashMap::with_capacity(targets.len());
    let mut rescanned_subtrees = 0usize;

    for (node_id, abs_path, recursive) in targets {
        let in_firmlink = ctx.is_inside_firmlink(abs_path);
        let patch = if *recursive {
            rescanned_subtrees += 1;
            patch_recursive(&ctx, &mut pool, old, *node_id, abs_path, in_firmlink)?
        } else {
            patch_shallow(
                &ctx,
                &mut pool,
                old,
                *node_id,
                abs_path,
                in_firmlink,
                &mut rescanned_subtrees,
            )?
        };
        patches.insert(*node_id, patch);
    }

    Ok((patches, rescanned_subtrees))
}

fn patch_recursive(
    ctx: &WalkContext<'_>,
    pool: &mut Option<rayon::ThreadPool>,
    old: &ScanTree,
    node_id: NodeId,
    abs_path: &Path,
    in_firmlink: bool,
) -> Result<DirPatch, CoreError> {
    let name = old.name(node_id).to_owned();
    let fallback = old.node(node_id).map_or(0, |n| n.modified_epoch);
    let modified_epoch = dir_modified_epoch(abs_path).unwrap_or(fallback);
    let walked = run_walk_subtree(pool, ctx, abs_path, name, modified_epoch, in_firmlink)?;
    Ok(match walked {
        Some(raw) => DirPatch {
            kept_subtrees: Vec::new(),
            fresh_children: raw.children,
            permission_denied: raw.permission_denied,
            modified_epoch: Some(raw.modified_epoch),
        },
        None => DirPatch {
            kept_subtrees: Vec::new(),
            fresh_children: Vec::new(),
            permission_denied: false,
            modified_epoch: Some(modified_epoch),
        },
    })
}

fn patch_shallow(
    ctx: &WalkContext<'_>,
    pool: &mut Option<rayon::ThreadPool>,
    old: &ScanTree,
    node_id: NodeId,
    abs_path: &Path,
    in_firmlink: bool,
    rescanned_subtrees: &mut usize,
) -> Result<DirPatch, CoreError> {
    let entries = match read_dir_entries(abs_path) {
        Ok(entries) => entries,
        Err(err) if node_id == old.root_id() => return Err(err),
        Err(err) if is_permission_error(&err) => {
            return Ok(DirPatch {
                permission_denied: true,
                ..DirPatch::default()
            });
        }
        Err(err) => {
            tracing::debug!(path = %abs_path.display(), error = %err, "skipping unreadable dirty dir");
            return Ok(DirPatch::default());
        }
    };

    if node_id != old.root_id()
        && !entries.is_empty()
        && entries
            .iter()
            .all(|e| !ctx.allows_entry_dev(abs_path, e.dev, in_firmlink))
    {
        return Ok(DirPatch {
            modified_epoch: dir_modified_epoch(abs_path),
            ..DirPatch::default()
        });
    }

    let mut old_dirs: HashMap<&str, NodeId> = HashMap::new();
    let mut old_files: HashMap<&str, &FileNode> = HashMap::new();
    for cid in old.child_ids(node_id) {
        let Some(node) = old.node(cid) else { continue };
        if node.deleted {
            continue;
        }
        let name = old.name(cid);
        if node.kind == NodeKind::Directory {
            old_dirs.insert(name, cid);
        } else {
            old_files.insert(name, node);
        }
    }

    let mut kept_subtrees = Vec::new();
    let mut fresh_children = Vec::new();
    for entry in entries {
        if entry.kind == NodeKind::Directory {
            let child_path = abs_path.join(&entry.name);
            let (descend, next_fw) = ctx.should_descend(&child_path, entry.dev, in_firmlink);
            if !descend {
                continue;
            }
            if let Some(&existing_id) = old_dirs.get(entry.name.as_str()) {
                kept_subtrees.push(existing_id);
            } else {
                *rescanned_subtrees += 1;
                if let Some(sub) = run_walk_subtree(
                    pool,
                    ctx,
                    &child_path,
                    entry.name,
                    entry.modified_epoch,
                    next_fw,
                )? {
                    fresh_children.push(sub);
                }
            }
        } else if is_preserved_dedup_hardlink(&entry, &old_files) {
            fresh_children.push(RawTreeNode {
                name: entry.name,
                kind: entry.kind,
                physical_size: 0,
                logical_size: entry.logical_size,
                modified_epoch: entry.modified_epoch,
                permission_denied: false,
                cloud_dataless: entry.cloud_dataless,
                children: Vec::new(),
            });
        } else {
            fresh_children.push(ctx.record_leaf(entry));
        }
    }

    Ok(DirPatch {
        kept_subtrees,
        fresh_children,
        permission_denied: false,
        modified_epoch: dir_modified_epoch(abs_path),
    })
}

fn run_walk_subtree(
    pool: &mut Option<rayon::ThreadPool>,
    ctx: &WalkContext<'_>,
    path: &Path,
    name: String,
    modified_epoch: i64,
    in_firmlink: bool,
) -> Result<Option<RawTreeNode>, CoreError> {
    if pool.is_none() {
        *pool = Some(build_scan_pool()?);
    }
    if let Some(active_pool) = pool.as_ref() {
        active_pool.install(|| walk_subtree(ctx, path, name, modified_epoch, in_firmlink))
    } else {
        walk_subtree(ctx, path, name, modified_epoch, in_firmlink)
    }
}

fn is_preserved_dedup_hardlink(entry: &DirEntryMeta, old_files: &HashMap<&str, &FileNode>) -> bool {
    entry.kind == NodeKind::File
        && entry.link_count > 1
        && entry.physical_size > 0
        && old_files.get(entry.name.as_str()).is_some_and(|old_node| {
            old_node.kind == NodeKind::File
                && old_node.physical_size == 0
                && old_node.logical_size == entry.logical_size
                && old_node.modified_epoch == entry.modified_epoch
        })
}

fn dir_modified_epoch(path: &Path) -> Option<i64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
}

#[cfg(test)]
#[path = "incremental_patch_tests.rs"]
mod tests;
