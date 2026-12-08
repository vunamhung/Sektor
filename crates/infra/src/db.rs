use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use rusqlite::{Connection, params};
use sektor_core::{CoreError, DirDelta, DirSnapshot, ScanRecord, ScanTree, compute_dir_deltas};

use crate::db_schema::{
    DEFAULT_MIN_DIR_BYTES, INSERT_SCAN_SQL, INSERT_SNAPSHOT_SQL, LIST_SCANS_ALL_SQL,
    LIST_SCANS_ROOT_SQL, LOAD_SNAPSHOTS_SQL, MIGRATION_V1, SNAPSHOT_LIMIT, SNAPSHOT_MAX_DEPTH,
    map_dir_snapshot, map_scan_record, storage_err, to_sql_i64,
};

/// Thread-safe SQLite database wrapper for scan history and directory snapshots.
#[derive(Debug, Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Opens a file-backed SQLite database in WAL mode and runs pending migrations.
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|err| storage_err("failed to create db dir", err))?;
        }
        let conn =
            Connection::open(path).map_err(|err| storage_err("failed to open sqlite", err))?;
        Self::init_connection(
            conn,
            "PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;",
        )
    }

    /// Opens an isolated in-memory SQLite database and runs pending migrations.
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()
            .map_err(|err| storage_err("failed to open memory sqlite", err))?;
        Self::init_connection(
            conn,
            "PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;",
        )
    }

    fn init_connection(conn: Connection, pragmas: &str) -> Result<Self, CoreError> {
        conn.execute_batch(pragmas)
            .map_err(|err| storage_err("failed to configure sqlite", err))?;
        Self::migrate(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn migrate(conn: &Connection) -> Result<(), CoreError> {
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|err| storage_err("failed to read user_version", err))?;
        if version < 1 {
            conn.execute_batch(MIGRATION_V1)
                .map_err(|err| storage_err("migration v1 failed", err))?;
        }
        Ok(())
    }

    /// Persists a scan and its top directories (>= 10 MB) in a single transaction.
    pub fn save_scan(&self, tree: &ScanTree) -> Result<i64, CoreError> {
        self.save_scan_with_min_dir_bytes(tree, DEFAULT_MIN_DIR_BYTES)
    }

    /// Saves a live timeline snapshot for `tree` when no prior record exists or either the time
    /// interval (`min_interval_secs`) or physical byte delta (`min_delta_bytes`) threshold is met.
    pub fn maybe_save_live_snapshot(
        &self,
        tree: &ScanTree,
        min_interval_secs: i64,
        min_delta_bytes: u64,
    ) -> Result<bool, CoreError> {
        let root = tree.root_path.to_string_lossy();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .unwrap_or(0);
        let mut conn = self.conn.lock();
        let latest = Self::list_scans_conn(&conn, Some(&root), 1)?
            .into_iter()
            .next();
        let should_save = match latest {
            None => true,
            Some(prev) => {
                now.saturating_sub(prev.scanned_at) >= min_interval_secs
                    || tree
                        .stats
                        .total_physical_bytes
                        .abs_diff(prev.total_physical_bytes)
                        >= min_delta_bytes
            }
        };
        if !should_save {
            return Ok(false);
        }
        let snapshots =
            tree.top_directories(SNAPSHOT_MAX_DEPTH, DEFAULT_MIN_DIR_BYTES, SNAPSHOT_LIMIT);
        Self::insert_scan_conn(&mut conn, tree, &snapshots)?;
        Ok(true)
    }

    /// Persists a scan and its top directories matching `min_dir_bytes` in one transaction.
    pub fn save_scan_with_min_dir_bytes(
        &self,
        tree: &ScanTree,
        min_dir_bytes: u64,
    ) -> Result<i64, CoreError> {
        let snapshots = tree.top_directories(SNAPSHOT_MAX_DEPTH, min_dir_bytes, SNAPSHOT_LIMIT);
        let mut conn = self.conn.lock();
        Self::insert_scan_conn(&mut conn, tree, &snapshots)
    }

    fn insert_scan_conn(
        conn: &mut Connection,
        tree: &ScanTree,
        snapshots: &[DirSnapshot],
    ) -> Result<i64, CoreError> {
        let root_path = tree.root_path.to_string_lossy();
        let stats = &tree.stats;
        let tx = conn
            .transaction()
            .map_err(|err| storage_err("failed to start scan transaction", err))?;

        tx.execute(
            INSERT_SCAN_SQL,
            params![
                root_path.as_ref(),
                to_sql_i64(stats.total_physical_bytes),
                to_sql_i64(stats.total_logical_bytes),
                to_sql_i64(stats.file_count),
                to_sql_i64(stats.dir_count),
                stats.volume_total_bytes.map(to_sql_i64),
                stats.volume_free_bytes.map(to_sql_i64),
                to_sql_i64(stats.duration_ms),
            ],
        )
        .map_err(|err| storage_err("failed to insert scan", err))?;
        let scan_id = tx.last_insert_rowid();

        {
            let mut stmt = tx
                .prepare(INSERT_SNAPSHOT_SQL)
                .map_err(|err| storage_err("failed to prepare snapshot insert", err))?;
            for snap in snapshots {
                stmt.execute(params![
                    scan_id,
                    &snap.rel_path,
                    to_sql_i64(snap.physical_size),
                    to_sql_i64(snap.file_count),
                ])
                .map_err(|err| storage_err("failed to insert snapshot", err))?;
            }
        }

        tx.commit()
            .map_err(|err| storage_err("failed to commit scan", err))?;
        Ok(scan_id)
    }

    /// Lists historical scans ordered newest-first, optionally filtered by `root_path`.
    pub fn list_scans(
        &self,
        root_path: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ScanRecord>, CoreError> {
        Self::list_scans_conn(&self.conn.lock(), root_path, limit)
    }

    /// Loads directory snapshots for `scan_id`, ordered largest-first.
    pub fn load_snapshots(&self, scan_id: i64) -> Result<Vec<DirSnapshot>, CoreError> {
        Self::load_snapshots_conn(&self.conn.lock(), scan_id)
    }

    /// Returns `(previous, latest, deltas)` for the two most recent scans of `root_path`.
    pub fn latest_diff_for_root(
        &self,
        root_path: &str,
    ) -> Result<Option<(ScanRecord, ScanRecord, Vec<DirDelta>)>, CoreError> {
        let (previous, latest, prev_snaps, latest_snaps) = {
            let conn = self.conn.lock();
            let mut scans = Self::list_scans_conn(&conn, Some(root_path), 2)?.into_iter();
            let (Some(latest), Some(previous)) = (scans.next(), scans.next()) else {
                return Ok(None);
            };
            let prev_snaps = Self::load_snapshots_conn(&conn, previous.id)?;
            let latest_snaps = Self::load_snapshots_conn(&conn, latest.id)?;
            (previous, latest, prev_snaps, latest_snaps)
        };
        let deltas = compute_dir_deltas(&prev_snaps, &latest_snaps);
        Ok(Some((previous, latest, deltas)))
    }

    fn list_scans_conn(
        conn: &Connection,
        root_path: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ScanRecord>, CoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = if let Some(root) = root_path {
            let mut stmt = conn
                .prepare(LIST_SCANS_ROOT_SQL)
                .map_err(|err| storage_err("failed to prepare scan list query", err))?;
            stmt.query_map(params![root, limit_i64], map_scan_record)
                .map_err(|err| storage_err("failed to query scans", err))?
                .collect::<Result<Vec<_>, _>>()
        } else {
            let mut stmt = conn
                .prepare(LIST_SCANS_ALL_SQL)
                .map_err(|err| storage_err("failed to prepare scan list query", err))?;
            stmt.query_map(params![limit_i64], map_scan_record)
                .map_err(|err| storage_err("failed to query scans", err))?
                .collect::<Result<Vec<_>, _>>()
        };
        rows.map_err(|err| storage_err("failed to map scan row", err))
    }

    fn load_snapshots_conn(conn: &Connection, scan_id: i64) -> Result<Vec<DirSnapshot>, CoreError> {
        let mut stmt = conn
            .prepare(LOAD_SNAPSHOTS_SQL)
            .map_err(|err| storage_err("failed to prepare snapshot query", err))?;
        let rows = stmt
            .query_map(params![scan_id], map_dir_snapshot)
            .map_err(|err| storage_err("failed to query snapshots", err))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| storage_err("failed to map snapshot row", err))
    }
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
