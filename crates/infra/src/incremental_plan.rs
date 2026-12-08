use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use sektor_platform::FsDirtyDir;

use crate::scanner_guards::contains_cloud_storage;

const APFS_DATA_PREFIX: &str = "/System/Volumes/Data";
const SYNTHETIC_MACOS_ROOTS: [&str; 8] = [
    "/System/Volumes",
    "/Volumes",
    "/dev",
    "/.vol",
    "/.Spotlight-V100",
    "/.fseventsd",
    "/.DocumentRevisions-V100",
    "/.TemporaryItems",
];
pub(crate) const MAX_PATCH_DIRS: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedDir {
    pub(crate) abs_path: PathBuf,
    pub(crate) rel_path: String,
    pub(crate) recursive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DirtyPlan {
    UpToDate,
    Patch(Vec<PlannedDir>),
    FullRescan(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathState {
    Dir,
    NonDir,
    Missing,
}

pub(crate) fn plan_dirty_dirs(
    root: &Path,
    dirty: &[FsDirtyDir],
    ignore_prefixes: &[PathBuf],
) -> DirtyPlan {
    let firmlinks = active_firmlinks(root);
    plan_dirty_dirs_with(root, dirty, ignore_prefixes, firmlinks, inspect_path)
}

pub(crate) fn plan_dirty_dirs_with(
    root: &Path,
    dirty: &[FsDirtyDir],
    ignore_prefixes: &[PathBuf],
    firmlinks: &[PathBuf],
    inspect: impl Fn(&Path) -> PathState,
) -> DirtyPlan {
    let root_clean = strip_trailing_slashes(root);
    let root = root_clean.as_path();
    let ignores = build_ignore_prefixes(root, ignore_prefixes);
    let is_fs_root = root == Path::new("/");
    let skip_cloud_storage = !contains_cloud_storage(root);
    let mut merged: HashMap<String, (PathBuf, bool)> = HashMap::new();

    for item in dirty {
        let (normalized, from_data_vol) = normalize_apfs_prefix(root, &item.path);
        if normalized.as_os_str().is_empty() {
            continue;
        }
        if item.recursive && root.starts_with(&normalized) {
            return DirtyPlan::FullRescan("ancestor directory requires recursive rescan");
        }
        if ignores.iter().any(|p| normalized.starts_with(p))
            || (skip_cloud_storage && contains_cloud_storage(&normalized))
            || (is_fs_root && is_ignored_macos_root_path(&normalized, from_data_vol, firmlinks))
            || normalized.strip_prefix(root).is_err()
        {
            continue;
        }
        let Some((abs, rec)) = resolve_existing_dir(root, &normalized, item.recursive, &inspect)
        else {
            return DirtyPlan::FullRescan("root directory is no longer accessible");
        };
        let Some((clean_abs, rel_path)) = normalize_rel_and_abs(root, &abs) else {
            continue;
        };
        merged
            .entry(rel_path)
            .and_modify(|(_, existing)| *existing |= rec)
            .or_insert((clean_abs, rec));
    }

    if merged.get("").is_some_and(|(_, rec)| *rec) {
        return DirtyPlan::FullRescan("root directory requires recursive rescan");
    }

    crate::incremental_rollup::rollup_busy_subtrees(root, &mut merged, MAX_PATCH_DIRS);

    let mut out: Vec<PlannedDir> = merged
        .iter()
        .filter(|(rel, _)| !has_recursive_ancestor(rel, &merged))
        .map(|(rel, (abs, rec))| PlannedDir {
            abs_path: abs.clone(),
            rel_path: rel.clone(),
            recursive: *rec,
        })
        .collect();

    if out.is_empty() {
        return DirtyPlan::UpToDate;
    }
    if out.len() > MAX_PATCH_DIRS {
        return DirtyPlan::FullRescan("too many changed directories");
    }

    out.sort_by(|a, b| {
        (rel_depth(&a.rel_path), &a.rel_path).cmp(&(rel_depth(&b.rel_path), &b.rel_path))
    });
    DirtyPlan::Patch(out)
}

fn active_firmlinks(root: &Path) -> &'static [PathBuf] {
    static FIRMLINKS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    if root == Path::new("/") {
        FIRMLINKS.get_or_init(sektor_platform::macos_firmlinks)
    } else {
        &[]
    }
}

fn inspect_path(path: &Path) -> PathState {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => PathState::Dir,
        Ok(_) => PathState::NonDir,
        Err(_) => PathState::Missing,
    }
}

fn strip_trailing_slashes(path: &Path) -> PathBuf {
    path.components().collect()
}

fn build_ignore_prefixes(root: &Path, ignore_prefixes: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(ignore_prefixes.len());
    for prefix in ignore_prefixes.iter().filter(|p| !p.as_os_str().is_empty()) {
        let (norm, _) = normalize_apfs_prefix(root, prefix);
        if let Ok(canon) = std::fs::canonicalize(prefix) {
            let (canon_norm, _) = normalize_apfs_prefix(root, &canon);
            if canon_norm != norm {
                out.push(canon_norm);
            }
        }
        out.push(norm);
    }
    out
}

fn normalize_apfs_prefix(root: &Path, path: &Path) -> (PathBuf, bool) {
    let cleaned = strip_trailing_slashes(path);
    let data = Path::new(APFS_DATA_PREFIX);
    if !root.starts_with(data)
        && let Ok(rest) = cleaned.strip_prefix(data)
    {
        return (Path::new("/").join(rest), true);
    }
    (cleaned, false)
}

fn is_ignored_macos_root_path(path: &Path, from_data_vol: bool, firmlinks: &[PathBuf]) -> bool {
    if SYNTHETIC_MACOS_ROOTS.iter().any(|p| path.starts_with(p)) {
        return true;
    }
    from_data_vol
        && (path == Path::new("/")
            || (!firmlinks.is_empty() && !firmlinks.iter().any(|fl| path.starts_with(fl))))
}

fn resolve_existing_dir(
    root: &Path,
    path: &Path,
    recursive: bool,
    inspect: &impl Fn(&Path) -> PathState,
) -> Option<(PathBuf, bool)> {
    let (mut cur, mut keep_rec) = match inspect(path) {
        PathState::Dir => return Some((path.to_path_buf(), recursive)),
        PathState::NonDir => ((path != root).then(|| path.parent()).flatten()?, recursive),
        PathState::Missing => (path.parent()?, false),
    };
    while cur.starts_with(root) {
        if inspect(cur) == PathState::Dir {
            return Some((cur.to_path_buf(), keep_rec));
        }
        if cur == root {
            break;
        }
        keep_rec = false;
        cur = cur.parent()?;
    }
    None
}

fn normalize_rel_and_abs(root: &Path, abs: &Path) -> Option<(PathBuf, String)> {
    let rel = abs.strip_prefix(root).ok()?;
    let mut clean_abs = root.to_path_buf();
    let mut rel_str = String::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => {
                clean_abs.push(part);
                if !rel_str.is_empty() {
                    rel_str.push('/');
                }
                rel_str.push_str(&part.to_string_lossy());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some((clean_abs, rel_str))
}

fn has_recursive_ancestor(rel: &str, merged: &HashMap<String, (PathBuf, bool)>) -> bool {
    let mut cur = rel;
    while let Some((parent, _)) = cur.rsplit_once('/') {
        if merged.get(parent).is_some_and(|(_, rec)| *rec) {
            return true;
        }
        cur = parent;
    }
    false
}

fn rel_depth(rel: &str) -> usize {
    usize::from(!rel.is_empty()) + rel.bytes().filter(|&b| b == b'/').count()
}

#[cfg(test)]
#[path = "incremental_plan_tests.rs"]
mod tests;
