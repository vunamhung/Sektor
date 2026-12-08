use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use sektor_core::{CoreError, IndexMeta, IndexedTree, ScanTree, decode_index, encode_index_parts};

pub use crate::index_store_cache::{DEFAULT_MAX_CACHE_BYTES, IndexCacheStats};
use crate::index_store_cache::{clear_dir, evict_lru_in_dir, stats_in_dir};

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Persists and loads compact binary [`IndexedTree`] snapshots on disk per canonical scan root.
#[derive(Debug, Clone)]
pub struct IndexStore {
    dir: PathBuf,
    write_lock: Arc<Mutex<()>>,
}

impl IndexStore {
    /// Creates an index store rooted at `dir`.
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Returns the default per-user local data directory for binary scan indexes.
    #[must_use]
    pub fn default_dir(app_id: &str) -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(app_id)
            .join("indexes")
    }

    /// Returns the directory where `.skt` index files are stored.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Counts `.skt` index files and sums their byte lengths inside the store directory.
    #[must_use]
    pub fn stats(&self) -> IndexCacheStats {
        stats_in_dir(&self.dir)
    }

    /// Removes all `.skt` and stale `.tmp` files from the store directory, returning count removed.
    pub fn clear(&self) -> Result<usize, CoreError> {
        let _guard = self.write_lock.lock();
        clear_dir(&self.dir)
    }

    /// Evicts oldest `.skt` files until total cache size is at most `max_bytes`, keeping `keep_path`.
    pub fn evict_lru_to(
        &self,
        max_bytes: u64,
        keep_path: Option<&Path>,
    ) -> Result<usize, CoreError> {
        let _guard = self.write_lock.lock();
        evict_lru_in_dir(&self.dir, max_bytes, keep_path)
    }

    fn file_path(&self, canonical_root: &Path) -> PathBuf {
        let hash = root_hash(canonical_root);
        self.dir.join(format!("{hash:016x}.skt"))
    }

    /// Loads the cached index for `root`, returning `Ok(None)` if missing, corrupt, or mismatched.
    pub fn load(&self, root: &Path) -> Result<Option<IndexedTree>, CoreError> {
        let canonical_root = canonicalize_or_self(root);
        let path = self.file_path(&canonical_root);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(CoreError::Storage(format!(
                    "failed to read index {}: {err}",
                    path.display()
                )));
            }
        };

        let indexed = match decode_index(&bytes) {
            Ok(indexed) => indexed,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "ignoring corrupted or incompatible index file"
                );
                return Ok(None);
            }
        };

        if indexed.tree.root_path != canonical_root {
            tracing::warn!(
                expected = %canonical_root.display(),
                found = %indexed.tree.root_path.display(),
                "ignoring index file with mismatched root path"
            );
            return Ok(None);
        }
        Ok(Some(indexed))
    }

    /// Atomically encodes and persists `indexed` into the store directory.
    pub fn save(&self, indexed: &IndexedTree) -> Result<(), CoreError> {
        self.save_tree(&indexed.tree, indexed.meta)
    }

    /// Atomically encodes and persists `tree` with `meta` without cloning the tree arena.
    pub fn save_tree(&self, tree: &ScanTree, meta: IndexMeta) -> Result<(), CoreError> {
        let encoded = encode_index_parts(tree, meta);
        let _guard = self.write_lock.lock();
        self.write_encoded(&tree.root_path, &encoded)
    }

    /// Encodes and persists `tree` with `meta` only while `gen_counter` equals `expected_gen`.
    ///
    /// Checks `gen_counter` both before encoding and after acquiring the write lock so stale
    /// background saves can never overwrite a newer `.skt` index. Returns `Ok(true)` when written
    /// and `Ok(false)` when skipped due to a newer generation.
    pub fn save_tree_if_latest(
        &self,
        tree: &ScanTree,
        meta: IndexMeta,
        gen_counter: &AtomicU64,
        expected_gen: u64,
    ) -> Result<bool, CoreError> {
        if gen_counter.load(Ordering::Acquire) != expected_gen {
            return Ok(false);
        }
        let encoded = encode_index_parts(tree, meta);
        let _guard = self.write_lock.lock();
        if gen_counter.load(Ordering::Acquire) != expected_gen {
            return Ok(false);
        }
        self.write_encoded(&tree.root_path, &encoded)?;
        Ok(true)
    }

    fn write_encoded(&self, root_path: &Path, encoded: &[u8]) -> Result<(), CoreError> {
        fs::create_dir_all(&self.dir).map_err(|err| {
            CoreError::Storage(format!(
                "failed to create index directory {}: {err}",
                self.dir.display()
            ))
        })?;

        let canonical_root = canonicalize_or_self(root_path);
        let hash = root_hash(&canonical_root);
        let target = self.dir.join(format!("{hash:016x}.skt"));
        let pid = std::process::id();
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self.dir.join(format!("{hash:016x}.{pid}.{seq}.tmp"));

        if let Err(err) = fs::write(&tmp_path, encoded) {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreError::Storage(format!(
                "failed to write temporary index {}: {err}",
                tmp_path.display()
            )));
        }

        #[cfg(windows)]
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        if let Err(err) = fs::rename(&tmp_path, &target) {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreError::Storage(format!(
                "failed to replace index {}: {err}",
                target.display()
            )));
        }
        if let Err(err) = evict_lru_in_dir(&self.dir, DEFAULT_MAX_CACHE_BYTES, Some(&target)) {
            tracing::warn!(error = %err, "failed to enforce index cache byte budget");
        }
        Ok(())
    }
}

fn canonicalize_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn root_hash(canonical_root: &Path) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in canonical_root.to_string_lossy().as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
#[path = "index_store_tests.rs"]
mod tests;
