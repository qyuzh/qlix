//! SQLite schema definitions and idempotent migrations.

/// Current schema version stored in SQLite's `user_version` pragma.
pub const CURRENT_SCHEMA_VERSION: i32 = 1;

/// Applies connection pragmas and any pending schema migrations.
pub fn apply(connection: &rusqlite::Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA busy_timeout = 5000;
        "#,
    )?;

    let version: i32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version >= CURRENT_SCHEMA_VERSION {
        return Ok(());
    }

    connection.execute_batch(
        r#"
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
    connection.execute_batch(&format!("PRAGMA user_version = {CURRENT_SCHEMA_VERSION};"))?;
    Ok(())
}
