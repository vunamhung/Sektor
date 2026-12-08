use std::path::Path;
use std::sync::Arc;

use app_core::{CoreError, NewNote, Note};
use parking_lot::Mutex;
use rusqlite::Connection;

/// Thread-safe SQLite database wrapper with versioned migrations.
#[derive(Debug, Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Opens a file-backed SQLite database and runs pending migrations.
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| CoreError::Storage(format!("failed to create db dir: {err}")))?;
        }
        let conn = Connection::open(path)
            .map_err(|err| CoreError::Storage(format!("failed to open sqlite: {err}")))?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")
            .map_err(|err| CoreError::Storage(format!("failed to configure sqlite: {err}")))?;
        Self::migrate(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Opens an isolated in-memory SQLite database and runs pending migrations.
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()
            .map_err(|err| CoreError::Storage(format!("failed to open memory sqlite: {err}")))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|err| CoreError::Storage(format!("failed to configure sqlite: {err}")))?;
        Self::migrate(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn migrate(conn: &Connection) -> Result<(), CoreError> {
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|err| CoreError::Storage(format!("failed to read user_version: {err}")))?;

        if version < 1 {
            conn.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS notes (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    title TEXT NOT NULL,
                    completed INTEGER NOT NULL DEFAULT 0,
                    created_at INTEGER NOT NULL DEFAULT (unixepoch())
                );
                PRAGMA user_version = 1;
                ",
            )
            .map_err(|err| CoreError::Storage(format!("migration v1 failed: {err}")))?;
        }

        Ok(())
    }

    /// Inserts a validated note and returns the persisted record.
    pub fn create_note(&self, note: &NewNote) -> Result<Note, CoreError> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO notes (title) VALUES (?1)",
            rusqlite::params![note.title()],
        )
        .map_err(|err| CoreError::Storage(format!("failed to insert note: {err}")))?;
        let id = conn.last_insert_rowid();
        conn.query_row(
            "SELECT id, title, completed, created_at FROM notes WHERE id = ?1",
            rusqlite::params![id],
            Self::map_note,
        )
        .map_err(|err| CoreError::Storage(format!("failed to fetch created note: {err}")))
    }

    /// Lists all notes ordered by newest first.
    pub fn list_notes(&self) -> Result<Vec<Note>, CoreError> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT id, title, completed, created_at FROM notes ORDER BY id DESC")
            .map_err(|err| CoreError::Storage(format!("failed to prepare list query: {err}")))?;
        let rows = stmt
            .query_map([], Self::map_note)
            .map_err(|err| CoreError::Storage(format!("failed to query notes: {err}")))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| CoreError::Storage(format!("failed to map note row: {err}")))
    }

    /// Toggles the `completed` status of a note by `id`.
    pub fn toggle_note(&self, id: i64) -> Result<Note, CoreError> {
        let conn = self.conn.lock();
        let updated = conn
            .execute(
                "UPDATE notes SET completed = 1 - completed WHERE id = ?1",
                rusqlite::params![id],
            )
            .map_err(|err| CoreError::Storage(format!("failed to toggle note: {err}")))?;
        if updated == 0 {
            return Err(CoreError::NotFound(format!("note {id}")));
        }
        conn.query_row(
            "SELECT id, title, completed, created_at FROM notes WHERE id = ?1",
            rusqlite::params![id],
            Self::map_note,
        )
        .map_err(|err| CoreError::Storage(format!("failed to fetch toggled note: {err}")))
    }

    /// Deletes a note by `id`.
    pub fn delete_note(&self, id: i64) -> Result<(), CoreError> {
        let conn = self.conn.lock();
        let deleted = conn
            .execute("DELETE FROM notes WHERE id = ?1", rusqlite::params![id])
            .map_err(|err| CoreError::Storage(format!("failed to delete note: {err}")))?;
        if deleted == 0 {
            return Err(CoreError::NotFound(format!("note {id}")));
        }
        Ok(())
    }

    fn map_note(row: &rusqlite::Row<'_>) -> rusqlite::Result<Note> {
        let completed_int: i64 = row.get(2)?;
        Ok(Note {
            id: row.get(0)?,
            title: row.get(1)?,
            completed: completed_int != 0,
            created_at: row.get(3)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_migrations_are_idempotent() {
        let db = Database::open_in_memory().expect("open in memory");
        {
            let conn = db.conn.lock();
            Database::migrate(&conn).expect("second migration run should succeed");
            let version: i64 = conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("query user_version");
            assert_eq!(version, 1);
        }
    }

    #[test]
    fn test_db_crud_lifecycle() {
        let db = Database::open_in_memory().expect("open in memory");
        let created = db
            .create_note(&NewNote::try_new("Build GPUI template").expect("valid"))
            .expect("create note");
        assert!(!created.completed);

        let list = db.list_notes().expect("list notes");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "Build GPUI template");

        let toggled = db.toggle_note(created.id).expect("toggle note");
        assert!(toggled.completed);

        db.delete_note(created.id).expect("delete note");
        assert_eq!(db.list_notes().expect("list after delete").len(), 0);
    }
}
