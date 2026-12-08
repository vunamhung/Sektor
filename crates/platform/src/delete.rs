//! Guarded permanent deletion that refuses system roots, OS directories, and home directories.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use sektor_core::CoreError;

use crate::fallback::map_io_error;

/// Protected top-level Unix/macOS directories that must never be permanently deleted.
#[cfg(not(windows))]
const PROTECTED_UNIX_PATHS: &[&str] = &[
    "/System",
    "/System/Volumes",
    "/System/Volumes/Data",
    "/Applications",
    "/Users",
    "/Library",
    "/usr",
    "/bin",
    "/sbin",
    "/etc",
    "/var",
    "/private",
    "/private/etc",
    "/private/var",
    "/private/tmp",
    "/tmp",
    "/Volumes",
    "/dev",
    "/home",
    "/root",
    "/proc",
    "/sys",
    "/boot",
];

#[cfg(windows)]
const PROTECTED_WINDOWS_DIRS: &[&str] = &[
    "windows",
    "users",
    "program files",
    "program files (x86)",
    "programdata",
];

/// Permanently deletes `path` (unlinking files/symlinks or recursively removing directories)
/// after enforcing strict protection against deleting roots, system directories, or `$HOME`.
pub fn delete_permanently(path: &Path) -> Result<(), CoreError> {
    validate_deletable_path(path)?;

    // Strip trailing slashes on non-root paths so `lstat` never follows a directory symlink.
    let target: PathBuf = path.components().collect();
    let meta = fs::symlink_metadata(&target)
        .map_err(|err| map_io_error("symlink_metadata", path, &err))?;
    let ft = meta.file_type();

    #[cfg(windows)]
    if ft.is_symlink() {
        return fs::remove_file(&target)
            .or_else(|_| fs::remove_dir(&target))
            .map_err(|err| map_io_error("remove_symlink", path, &err));
    }

    if ft.is_dir() {
        #[cfg(unix)]
        reject_mount_boundary(&target, &meta)?;
        fs::remove_dir_all(&target).map_err(|err| map_io_error("remove_dir_all", path, &err))
    } else {
        // Covers regular files, Unix symlinks (including symlinks to dirs), FIFOs, and sockets.
        fs::remove_file(&target).map_err(|err| map_io_error("remove_file", path, &err))
    }
}

#[cfg(unix)]
fn reject_mount_boundary(target: &Path, meta: &fs::Metadata) -> Result<(), CoreError> {
    use std::os::unix::fs::MetadataExt;

    let canon = fs::canonicalize(target).ok();
    let parent = canon
        .as_deref()
        .and_then(Path::parent)
        .or_else(|| target.parent().filter(|p| !p.as_os_str().is_empty()))
        .unwrap_or_else(|| Path::new("."));
    let parent_meta = fs::symlink_metadata(parent)
        .map_err(|err| map_io_error("symlink_metadata", parent, &err))?;
    if meta.dev() != parent_meta.dev() {
        return Err(CoreError::Validation(
            "cannot permanently delete a volume mount point or firmlink boundary".to_owned(),
        ));
    }
    Ok(())
}

/// Validates that `path` is safe to permanently delete.
pub(crate) fn validate_deletable_path(path: &Path) -> Result<(), CoreError> {
    if path.as_os_str().is_empty() {
        return Err(CoreError::Validation(
            "cannot permanently delete an empty path".to_owned(),
        ));
    }

    let abs = if path.is_relative() {
        env::current_dir()
            .map_err(|err| CoreError::Platform(format!("resolve current_dir: {err}")))?
            .join(path)
    } else {
        path.to_path_buf()
    };

    let lexical = normalize_lexical(&abs);
    check_normalized_path(&lexical, path)?;

    if let Some(canonical) = resolve_canonical_target(&abs) {
        let canon_norm = normalize_lexical(&canonical);
        check_normalized_path(&canon_norm, path)?;
    }

    Ok(())
}

fn resolve_canonical_target(abs: &Path) -> Option<PathBuf> {
    let cleaned: PathBuf = abs.components().collect();
    let is_direct_symlink =
        fs::symlink_metadata(&cleaned).is_ok_and(|meta| meta.file_type().is_symlink());
    let ends_with_normal = matches!(cleaned.components().next_back(), Some(Component::Normal(_)));

    if is_direct_symlink && ends_with_normal {
        let parent = cleaned.parent().and_then(|p| fs::canonicalize(p).ok())?;
        let name = cleaned.file_name()?;
        return Some(parent.join(name));
    }

    fs::canonicalize(&cleaned).ok()
}

fn check_normalized_path(normalized: &Path, original: &Path) -> Result<(), CoreError> {
    if !normalized
        .components()
        .any(|comp| matches!(comp, Component::Normal(_)))
    {
        return Err(CoreError::Validation(format!(
            "refusing to permanently delete filesystem root: {}",
            original.display()
        )));
    }
    if is_protected_system_path(normalized) {
        return Err(CoreError::Validation(format!(
            "refusing to permanently delete protected system directory: {}",
            original.display()
        )));
    }
    if is_home_directory(normalized) {
        return Err(CoreError::Validation(format!(
            "refusing to permanently delete home directory: {}",
            original.display()
        )));
    }
    Ok(())
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push(comp.as_os_str());
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

fn is_protected_system_path(normalized: &Path) -> bool {
    #[cfg(not(windows))]
    {
        PROTECTED_UNIX_PATHS
            .iter()
            .any(|protected| paths_equal(normalized, Path::new(protected)))
    }
    #[cfg(windows)]
    {
        let normals: Vec<String> = normalized
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
                _ => None,
            })
            .collect();
        if normals.len() == 1 && PROTECTED_WINDOWS_DIRS.contains(&normals[0].as_str()) {
            return true;
        }
        if let Some(sys_root) = env::var_os("SystemRoot").or_else(|| env::var_os("WINDIR"))
            && paths_equal(normalized, &normalize_lexical(Path::new(&sys_root)))
        {
            return true;
        }
        false
    }
}

fn is_home_directory(normalized: &Path) -> bool {
    for var in ["HOME", "USERPROFILE"] {
        let Some(raw) = env::var_os(var).filter(|v| !v.is_empty()) else {
            continue;
        };
        let home_path = PathBuf::from(raw);
        if paths_equal(normalized, &normalize_lexical(&home_path)) {
            return true;
        }
        if let Ok(canon_home) = fs::canonicalize(&home_path)
            && paths_equal(normalized, &normalize_lexical(&canon_home))
        {
            return true;
        }
    }
    false
}

fn paths_equal(lhs: &Path, rhs: &Path) -> bool {
    #[cfg(windows)]
    {
        let l = lhs.to_string_lossy();
        let r = rhs.to_string_lossy();
        let l = l.strip_prefix(r"\\?\").unwrap_or(&l);
        let r = r.strip_prefix(r"\\?\").unwrap_or(&r);
        l.eq_ignore_ascii_case(r)
    }
    #[cfg(target_os = "macos")]
    {
        lhs.to_string_lossy()
            .eq_ignore_ascii_case(&rhs.to_string_lossy())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        lhs == rhs
    }
}
