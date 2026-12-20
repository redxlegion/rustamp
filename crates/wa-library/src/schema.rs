//! Database schema and migrations.
//!
//! Migrations are plain SQL applied in order inside a transaction; `PRAGMA user_version`
//! records how many have been applied. A database written by a newer build is refused
//! rather than downgraded.

use crate::error::LibraryError;
use rusqlite::Connection;

/// Highest schema version this build understands.
pub const VERSION: u32 = 2;

/// Migration 1: files, tracks and indexed folders.
pub const MIGRATION_1: &str = "
CREATE TABLE files (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    path       TEXT    NOT NULL UNIQUE,
    size       INTEGER NOT NULL,
    mtime      INTEGER NOT NULL,
    indexed_at INTEGER NOT NULL
);

CREATE TABLE tracks (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    file_id      INTEGER NOT NULL UNIQUE REFERENCES files(id) ON DELETE CASCADE,
    title        TEXT,
    artist       TEXT,
    album        TEXT,
    album_artist TEXT,
    genre        TEXT,
    year         INTEGER,
    track_number INTEGER,
    disc_number  INTEGER,
    duration_ms  INTEGER,
    sample_rate  INTEGER,
    channels     INTEGER,
    bitrate      INTEGER,
    container    TEXT
);

CREATE TABLE folders (
    id   INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE
);

CREATE INDEX tracks_artist_idx ON tracks(artist);
CREATE INDEX tracks_album_idx ON tracks(album);
";

/// Migration 2, part one: artwork storage.
pub const MIGRATION_2_ARTWORK: &str = "
CREATE TABLE artwork (
    id   INTEGER PRIMARY KEY AUTOINCREMENT,
    hash TEXT    NOT NULL UNIQUE,
    mime TEXT    NOT NULL,
    data BLOB    NOT NULL
);

CREATE TABLE track_artwork (
    track_id   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    artwork_id INTEGER NOT NULL REFERENCES artwork(id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    kind       TEXT    NOT NULL,
    PRIMARY KEY (track_id, position)
);
";

/// Migration 2, part two: full-text search, applied only when the build supports FTS5.
///
/// Rows that already existed are indexed explicitly, because triggers only cover changes
/// made after the index exists.
pub const MIGRATION_2_FTS: &str = "
CREATE VIRTUAL TABLE tracks_fts USING fts5(
    title, artist, album, album_artist, genre,
    content='tracks', content_rowid='id'
);

INSERT INTO tracks_fts(rowid, title, artist, album, album_artist, genre)
SELECT id, title, artist, album, album_artist, genre FROM tracks;

CREATE TRIGGER tracks_fts_insert AFTER INSERT ON tracks BEGIN
    INSERT INTO tracks_fts(rowid, title, artist, album, album_artist, genre)
    VALUES (new.id, new.title, new.artist, new.album, new.album_artist, new.genre);
END;

CREATE TRIGGER tracks_fts_delete AFTER DELETE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album, album_artist, genre)
    VALUES ('delete', old.id, old.title, old.artist, old.album, old.album_artist, old.genre);
END;

CREATE TRIGGER tracks_fts_update AFTER UPDATE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album, album_artist, genre)
    VALUES ('delete', old.id, old.title, old.artist, old.album, old.album_artist, old.genre);
    INSERT INTO tracks_fts(rowid, title, artist, album, album_artist, genre)
    VALUES (new.id, new.title, new.artist, new.album, new.album_artist, new.genre);
END;
";

/// Applies every pending migration and returns the resulting version.
pub(crate) fn migrate(conn: &Connection) -> Result<u32, LibraryError> {
    let found = user_version(conn)?;
    if found > VERSION {
        return Err(LibraryError::UnsupportedSchema {
            found,
            supported: VERSION,
        });
    }

    if found < 1 {
        let transaction = conn.unchecked_transaction()?;
        transaction.execute_batch(MIGRATION_1)?;
        set_user_version(&transaction, 1)?;
        transaction.commit()?;
    }

    if found < 2 {
        let transaction = conn.unchecked_transaction()?;
        transaction.execute_batch(MIGRATION_2_ARTWORK)?;
        if fts5_available(&transaction) {
            transaction.execute_batch(MIGRATION_2_FTS)?;
        }
        set_user_version(&transaction, 2)?;
        transaction.commit()?;
    }

    user_version(conn)
}

/// Reads `PRAGMA user_version`.
pub(crate) fn user_version(conn: &Connection) -> Result<u32, LibraryError> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(u32::try_from(version).unwrap_or(0))
}

fn set_user_version(conn: &Connection, version: u32) -> Result<(), LibraryError> {
    conn.execute_batch(&format!("PRAGMA user_version = {version}"))?;
    Ok(())
}

/// Returns `true` when this SQLite build can create FTS5 tables.
fn fts5_available(conn: &Connection) -> bool {
    conn.execute_batch(
        "CREATE VIRTUAL TABLE temp.__fts_probe USING fts5(probe);
         DROP TABLE temp.__fts_probe;",
    )
    .is_ok()
}

/// Returns `true` when the full-text index exists in this database.
pub(crate) fn has_fts(conn: &Connection) -> Result<bool, LibraryError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'tracks_fts'",
        [],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}
