use std::fmt::Display;

use rusqlite::Row;
use sektor_core::{CoreError, DirSnapshot, ScanRecord};

pub(crate) const SNAPSHOT_MAX_DEPTH: u8 = 4;
pub(crate) const DEFAULT_MIN_DIR_BYTES: u64 = 10_000_000;
pub(crate) const SNAPSHOT_LIMIT: usize = 500;

pub(crate) const MIGRATION_V1: &str = "\
BEGIN;
CREATE TABLE IF NOT EXISTS scans (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    root_path TEXT NOT NULL,
    scanned_at INTEGER NOT NULL DEFAULT (unixepoch()),
    total_physical_bytes INTEGER NOT NULL,
    total_logical_bytes INTEGER NOT NULL,
    file_count INTEGER NOT NULL,
    dir_count INTEGER NOT NULL,
    volume_total_bytes INTEGER,
    volume_free_bytes INTEGER,
    duration_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_scans_root_time ON scans (root_path, scanned_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS dir_snapshots (
    scan_id INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    physical_size INTEGER NOT NULL,
    file_count INTEGER NOT NULL,
    PRIMARY KEY (scan_id, rel_path)
);
PRAGMA user_version = 1;
COMMIT;";

pub(crate) const INSERT_SCAN_SQL: &str = "\
INSERT INTO scans (root_path, total_physical_bytes, total_logical_bytes, \
file_count, dir_count, volume_total_bytes, volume_free_bytes, duration_ms) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";

pub(crate) const INSERT_SNAPSHOT_SQL: &str = "\
INSERT OR REPLACE INTO dir_snapshots (scan_id, rel_path, physical_size, file_count) \
VALUES (?1, ?2, ?3, ?4)";

pub(crate) const LIST_SCANS_ROOT_SQL: &str = "\
SELECT id, root_path, scanned_at, total_physical_bytes, total_logical_bytes,
       file_count, dir_count, volume_total_bytes, volume_free_bytes, duration_ms
FROM scans WHERE root_path = ?1 ORDER BY scanned_at DESC, id DESC LIMIT ?2";

pub(crate) const LIST_SCANS_ALL_SQL: &str = "\
SELECT id, root_path, scanned_at, total_physical_bytes, total_logical_bytes,
       file_count, dir_count, volume_total_bytes, volume_free_bytes, duration_ms
FROM scans ORDER BY scanned_at DESC, id DESC LIMIT ?1";

pub(crate) const LOAD_SNAPSHOTS_SQL: &str = "\
SELECT rel_path, physical_size, file_count FROM dir_snapshots \
WHERE scan_id = ?1 ORDER BY physical_size DESC, rel_path ASC";

pub(crate) fn storage_err(context: &str, err: impl Display) -> CoreError {
    CoreError::Storage(format!("{context}: {err}"))
}

pub(crate) fn to_sql_i64(val: u64) -> i64 {
    i64::try_from(val).unwrap_or(i64::MAX)
}

pub(crate) fn from_sql_u64(val: i64) -> u64 {
    u64::try_from(val).unwrap_or(0)
}

pub(crate) fn map_scan_record(row: &Row<'_>) -> rusqlite::Result<ScanRecord> {
    Ok(ScanRecord {
        id: row.get(0)?,
        root_path: row.get(1)?,
        scanned_at: row.get(2)?,
        total_physical_bytes: from_sql_u64(row.get(3)?),
        total_logical_bytes: from_sql_u64(row.get(4)?),
        file_count: from_sql_u64(row.get(5)?),
        dir_count: from_sql_u64(row.get(6)?),
        volume_total_bytes: row.get::<_, Option<i64>>(7)?.map(from_sql_u64),
        volume_free_bytes: row.get::<_, Option<i64>>(8)?.map(from_sql_u64),
        duration_ms: from_sql_u64(row.get(9)?),
    })
}

pub(crate) fn map_dir_snapshot(row: &Row<'_>) -> rusqlite::Result<DirSnapshot> {
    Ok(DirSnapshot {
        rel_path: row.get(0)?,
        physical_size: from_sql_u64(row.get(1)?),
        file_count: from_sql_u64(row.get(2)?),
    })
}
