//! SQLite schema and file-index queries.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use tokio_rusqlite::{Connection, params};

use crate::domain::{model::ItemKind, query::normalize};

/// A file or directory stored in the index.
#[derive(Debug, Clone)]
pub struct FileRecord {
    /// Absolute or root-relative filesystem path.
    pub path: PathBuf,
    /// File name without its parent directory.
    pub name: String,
    /// Normalized file name used for search.
    pub name_fold: String,
    /// Normalized full path used for search.
    pub path_fold: String,
    /// Record kind.
    pub kind: ItemKind,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: Option<i64>,
    /// File size in bytes.
    pub size: Option<i64>,
    /// Indexed root identifier.
    pub root_id: i64,
}

impl FileRecord {
    /// Creates a normalized file record.
    pub fn new(
        path: PathBuf,
        kind: ItemKind,
        mtime_ns: Option<i64>,
        size: Option<i64>,
        root_id: i64,
    ) -> Self {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let name_fold = normalize(&name);
        let path_fold = normalize(&path.to_string_lossy());
        Self {
            path,
            name,
            name_fold,
            path_fold,
            kind,
            mtime_ns,
            size,
            root_id,
        }
    }
}

/// Asynchronous SQLite index handle.
#[derive(Clone)]
pub struct IndexDatabase {
    /// Dedicated SQLite worker connection.
    connection: Connection,
}

impl fmt::Debug for IndexDatabase {
    /// Formats the database handle without exposing SQLite internals.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IndexDatabase")
            .finish_non_exhaustive()
    }
}

impl IndexDatabase {
    /// Opens an index database and runs migrations.
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        let connection = Connection::open(path).await?;
        let database = Self { connection };
        database.initialize().await?;
        Ok(database)
    }

    /// Opens an in-memory database for tests and short-lived probes.
    pub async fn open_in_memory() -> anyhow::Result<Self> {
        let connection = Connection::open_in_memory().await?;
        let database = Self { connection };
        database.initialize().await?;
        Ok(database)
    }

    /// Creates tables, FTS5 tables, and synchronization triggers.
    pub async fn initialize(&self) -> anyhow::Result<()> {
        self.connection
            .call(|connection| {
                connection.execute_batch(
                    r#"
                    PRAGMA journal_mode = WAL;
                    PRAGMA synchronous = NORMAL;
                    PRAGMA busy_timeout = 5000;

                    CREATE TABLE IF NOT EXISTS files (
                        id          INTEGER PRIMARY KEY,
                        path        TEXT NOT NULL UNIQUE,
                        name        TEXT NOT NULL,
                        name_fold   TEXT NOT NULL,
                        path_fold   TEXT NOT NULL,
                        kind        INTEGER NOT NULL,
                        mtime_ns    INTEGER,
                        size        INTEGER,
                        root_id     INTEGER NOT NULL
                    );

                    CREATE VIRTUAL TABLE IF NOT EXISTS files_fts USING fts5(
                        name_fold,
                        path_fold,
                        content='files',
                        content_rowid='id',
                        tokenize='trigram case_sensitive 0'
                    );

                    CREATE TRIGGER IF NOT EXISTS files_ai AFTER INSERT ON files BEGIN
                        INSERT INTO files_fts(rowid, name_fold, path_fold)
                        VALUES (new.id, new.name_fold, new.path_fold);
                    END;

                    CREATE TRIGGER IF NOT EXISTS files_ad AFTER DELETE ON files BEGIN
                        INSERT INTO files_fts(files_fts, rowid, name_fold, path_fold)
                        VALUES ('delete', old.id, old.name_fold, old.path_fold);
                    END;

                    CREATE TRIGGER IF NOT EXISTS files_au AFTER UPDATE ON files BEGIN
                        INSERT INTO files_fts(files_fts, rowid, name_fold, path_fold)
                        VALUES ('delete', old.id, old.name_fold, old.path_fold);
                        INSERT INTO files_fts(rowid, name_fold, path_fold)
                        VALUES (new.id, new.name_fold, new.path_fold);
                    END;

                    CREATE TABLE IF NOT EXISTS frecency (
                        path         TEXT PRIMARY KEY,
                        use_count    INTEGER NOT NULL DEFAULT 0,
                        last_used_ns INTEGER NOT NULL
                    );
                    "#,
                )?;
                Ok::<(), rusqlite::Error>(())
            })
            .await?;
        Ok(())
    }

    /// Deletes all indexed files.
    pub async fn clear(&self) -> anyhow::Result<()> {
        self.connection
            .call(|connection| {
                connection.execute("DELETE FROM files", [])?;
                Ok::<(), rusqlite::Error>(())
            })
            .await?;
        Ok(())
    }

    /// Inserts or updates a batch of file records.
    pub async fn upsert_files(&self, records: Vec<FileRecord>) -> anyhow::Result<()> {
        if records.is_empty() {
            return Ok(());
        }

        self.connection
            .call(move |connection| {
                let transaction = connection.transaction()?;
                {
                    let mut statement = transaction.prepare_cached(
                        r#"
                        INSERT INTO files (path, name, name_fold, path_fold, kind, mtime_ns, size, root_id)
                        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                        ON CONFLICT(path) DO UPDATE SET
                            name = excluded.name,
                            name_fold = excluded.name_fold,
                            path_fold = excluded.path_fold,
                            kind = excluded.kind,
                            mtime_ns = excluded.mtime_ns,
                            size = excluded.size,
                            root_id = excluded.root_id
                        "#,
                    )?;
                    for record in records {
                        statement.execute(params![
                            record.path.to_string_lossy(),
                            record.name,
                            record.name_fold,
                            record.path_fold,
                            kind_to_i64(record.kind),
                            record.mtime_ns,
                            record.size,
                            record.root_id,
                        ])?;
                    }
                }
                transaction.commit()?;
                Ok::<(), rusqlite::Error>(())
            })
            .await?;
        Ok(())
    }

    /// Removes a path from the index.
    pub async fn remove_path(&self, path: PathBuf) -> anyhow::Result<()> {
        self.connection
            .call(move |connection| {
                connection.execute(
                    "DELETE FROM files WHERE path = ?1",
                    params![path.to_string_lossy()],
                )?;
                Ok::<(), rusqlite::Error>(())
            })
            .await?;
        Ok(())
    }

    /// Searches indexed file names and paths.
    pub async fn search(&self, query: &str, limit: usize) -> anyhow::Result<Vec<FileRecord>> {
        let normalized = normalize(query.trim());
        if normalized.is_empty() {
            return Ok(Vec::new());
        }

        self.connection
            .call(move |connection| {
                let mut records = Vec::new();
                if normalized.chars().count() >= 3 {
                    let fts_query = format!("\"{}\"", normalized.replace('"', "\"\""));
                    let mut statement = connection.prepare_cached(
                        r#"
                        SELECT f.path, f.name, f.name_fold, f.path_fold, f.kind, f.mtime_ns, f.size, f.root_id
                        FROM files_fts
                        JOIN files f ON f.id = files_fts.rowid
                        WHERE files_fts MATCH ?1
                        LIMIT ?2
                        "#,
                    )?;
                    let rows = statement.query_map(params![fts_query, limit as i64], row_to_record)?;
                    for row in rows {
                        records.push(row?);
                    }
                } else {
                    let like = format!("%{normalized}%");
                    let mut statement = connection.prepare_cached(
                        r#"
                        SELECT path, name, name_fold, path_fold, kind, mtime_ns, size, root_id
                        FROM files
                        WHERE name_fold LIKE ?1 OR path_fold LIKE ?1
                        LIMIT ?2
                        "#,
                    )?;
                    let rows = statement.query_map(params![like, limit as i64], row_to_record)?;
                    for row in rows {
                        records.push(row?);
                    }
                }
                Ok::<Vec<FileRecord>, rusqlite::Error>(records)
            })
            .await
            .map_err(Into::into)
    }

    /// Returns the number of indexed entries.
    pub async fn count(&self) -> anyhow::Result<u64> {
        let count = self
            .connection
            .call(|connection| {
                let count: i64 =
                    connection.query_row("SELECT COUNT(*) FROM files", [], |row| row.get(0))?;
                Ok::<u64, rusqlite::Error>(count as u64)
            })
            .await?;
        Ok(count)
    }
}

/// Converts a database row into a file record.
fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<FileRecord> {
    let kind = i64_to_kind(row.get(4)?);
    Ok(FileRecord {
        path: PathBuf::from(row.get::<_, String>(0)?),
        name: row.get(1)?,
        name_fold: row.get(2)?,
        path_fold: row.get(3)?,
        kind,
        mtime_ns: row.get(5)?,
        size: row.get(6)?,
        root_id: row.get(7)?,
    })
}

/// Converts an item kind into its database representation.
fn kind_to_i64(kind: ItemKind) -> i64 {
    match kind {
        ItemKind::Application | ItemKind::SystemAction | ItemKind::File => 0,
        ItemKind::Directory => 1,
    }
}

/// Converts a database kind into an item kind.
fn i64_to_kind(kind: i64) -> ItemKind {
    if kind == 1 {
        ItemKind::Directory
    } else {
        ItemKind::File
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies that inserted filenames are searchable through FTS5.
    #[tokio::test]
    async fn indexes_and_finds_file_names() {
        let database = IndexDatabase::open_in_memory().await.unwrap();
        database
            .upsert_files(vec![FileRecord::new(
                PathBuf::from("/home/me/project/src/main.rs"),
                ItemKind::File,
                None,
                Some(42),
                0,
            )])
            .await
            .unwrap();

        let results = database.search("main", 10).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "main.rs");
    }

    /// Verifies that updates replace stale FTS5 entries.
    #[tokio::test]
    async fn updates_are_visible_to_fts() {
        let database = IndexDatabase::open_in_memory().await.unwrap();
        let path = PathBuf::from("/home/me/file.txt");
        let mut record = FileRecord::new(path.clone(), ItemKind::File, None, None, 0);
        database.upsert_files(vec![record.clone()]).await.unwrap();

        record.name = "new-name.txt".to_string();
        record.name_fold = crate::domain::query::normalize(&record.name);
        database.upsert_files(vec![record]).await.unwrap();

        assert!(database.search("old-name", 10).await.unwrap().is_empty());
        assert_eq!(database.search("new-name", 10).await.unwrap().len(), 1);
    }
}
