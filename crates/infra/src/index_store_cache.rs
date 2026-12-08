use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sektor_core::CoreError;

/// Default maximum total byte budget for persisted `.skt` binary index files (1 GB).
pub const DEFAULT_MAX_CACHE_BYTES: u64 = 1_000_000_000;

/// Summary of `.skt` binary index cache usage on disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexCacheStats {
    pub file_count: usize,
    pub total_bytes: u64,
}

pub(crate) fn stats_in_dir(dir: &Path) -> IndexCacheStats {
    let Ok(entries) = collect_skt_entries(dir) else {
        return IndexCacheStats::default();
    };
    let total_bytes = entries
        .iter()
        .fold(0u64, |acc, (_, len, _)| acc.saturating_add(*len));
    IndexCacheStats {
        file_count: entries.len(),
        total_bytes,
    }
}

pub(crate) fn clear_dir(dir: &Path) -> Result<usize, CoreError> {
    let read_dir = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(0),
        Err(err) => {
            return Err(CoreError::Storage(format!(
                "failed to list index directory {}: {err}",
                dir.display()
            )));
        }
    };
    let mut removed = 0usize;
    for entry in read_dir.flatten() {
        let path = entry.path();
        if (!has_ext(&path, "skt") && !has_ext(&path, "tmp"))
            || !entry.file_type().is_ok_and(|ft| ft.is_file())
        {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => removed += 1,
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(CoreError::Storage(format!(
                    "failed to remove index file {}: {err}",
                    path.display()
                )));
            }
        }
    }
    Ok(removed)
}

pub(crate) fn evict_lru_in_dir(
    dir: &Path,
    max_bytes: u64,
    keep_path: Option<&Path>,
) -> Result<usize, CoreError> {
    let mut entries = collect_skt_entries(dir)?;
    let mut total_bytes = entries
        .iter()
        .fold(0u64, |acc, (_, len, _)| acc.saturating_add(*len));
    if total_bytes <= max_bytes {
        return Ok(0);
    }
    entries.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));

    let mut evicted = 0usize;
    for (path, len, _) in entries {
        if total_bytes <= max_bytes {
            break;
        }
        if keep_path.is_some_and(|keep| keep == path) {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => {
                total_bytes = total_bytes.saturating_sub(len);
                evicted += 1;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                total_bytes = total_bytes.saturating_sub(len);
            }
            Err(err) => {
                return Err(CoreError::Storage(format!(
                    "failed to evict index {}: {err}",
                    path.display()
                )));
            }
        }
    }
    Ok(evicted)
}

fn collect_skt_entries(dir: &Path) -> Result<Vec<(PathBuf, u64, SystemTime)>, CoreError> {
    let read_dir = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(CoreError::Storage(format!(
                "failed to list index directory {}: {err}",
                dir.display()
            )));
        }
    };
    let mut out = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !has_ext(&path, "skt") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_file() {
            out.push((path, meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
        }
    }
    Ok(out)
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e == ext)
}
