//! SQLite-backed media library.
//!
//! The library indexes audio files, their tags and their artwork, and answers searches
//! ([ADR-0009](../../../docs/architecture/adr/0009-media-library-sqlite.md)). Indexing is
//! incremental: a file is only re-read when its size or modification time changed, and
//! files that disappeared are removed.
//!
//! Paths are stored as UTF-8 text. A file whose path is not valid UTF-8 cannot be indexed
//! and is reported as a failure rather than being stored with a lossy path.

#![forbid(unsafe_code)]

mod error;
mod schema;

pub use error::LibraryError;
pub use schema::{MIGRATION_1, MIGRATION_2_ARTWORK, MIGRATION_2_FTS, VERSION as SCHEMA_VERSION};

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use wa_core::{AUDIO_EXTENSIONS, scan_files};
use wa_metadata::{Artwork, ArtworkKind};

/// Most pictures stored per track; the rest are ignored to bound database size.
const MAX_ARTWORK_PER_TRACK: usize = 8;

const TRACK_COLUMNS: &str = "t.id, f.path, t.title, t.artist, t.album, t.album_artist, t.genre, \
     t.year, t.track_number, t.disc_number, t.duration_ms, t.sample_rate, t.channels, \
     t.bitrate, t.container";

/// One indexed track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// Database identifier.
    pub id: i64,
    /// Location of the file.
    pub path: PathBuf,
    /// Title.
    pub title: Option<String>,
    /// First listed artist.
    pub artist: Option<String>,
    /// Album title.
    pub album: Option<String>,
    /// Album artist.
    pub album_artist: Option<String>,
    /// First listed genre.
    pub genre: Option<String>,
    /// Release year.
    pub year: Option<u32>,
    /// Track number.
    pub track_number: Option<u32>,
    /// Disc number.
    pub disc_number: Option<u32>,
    /// Duration in milliseconds.
    pub duration_ms: Option<u64>,
    /// Sample rate in hertz.
    pub sample_rate: Option<u32>,
    /// Channel count.
    pub channels: Option<u16>,
    /// Bitrate in kilobits per second.
    pub bitrate: Option<u32>,
    /// Container format.
    pub container: Option<String>,
}

/// What one indexing run did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexReport {
    /// Files found below the folder.
    pub scanned: u64,
    /// Files added to the library.
    pub added: u64,
    /// Files whose contents changed and were re-read.
    pub updated: u64,
    /// Files that were already up to date.
    pub unchanged: u64,
    /// Files removed because they no longer exist.
    pub removed: u64,
    /// Files that could not be read or parsed.
    pub failed: u64,
}

/// A media library backed by SQLite.
pub struct Library {
    conn: Connection,
    has_fts: bool,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("schema_version", &self.schema_version().ok())
            .field("full_text_search", &self.has_fts)
            .finish_non_exhaustive()
    }
}

impl Library {
    /// Opens (and if necessary creates) the library database at `path`.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be opened, when a migration fails, or
    /// when the file was written by a newer build.
    pub fn open(path: &Path) -> Result<Self, LibraryError> {
        let conn = Connection::open(path)?;
        Self::prepare(conn)
    }

    /// Opens an in-memory library, which is useful for tests and dry runs.
    ///
    /// # Errors
    ///
    /// Returns an error when a migration fails.
    pub fn open_in_memory() -> Result<Self, LibraryError> {
        let conn = Connection::open_in_memory()?;
        Self::prepare(conn)
    }

    fn prepare(conn: Connection) -> Result<Self, LibraryError> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        schema::migrate(&conn)?;
        let has_fts = schema::has_fts(&conn)?;
        Ok(Self { conn, has_fts })
    }

    /// Returns the schema version of the open database.
    ///
    /// # Errors
    ///
    /// Returns an error when the version cannot be read.
    pub fn schema_version(&self) -> Result<u32, LibraryError> {
        schema::user_version(&self.conn)
    }

    /// Returns `true` when searches use the full-text index.
    pub const fn has_full_text_search(&self) -> bool {
        self.has_fts
    }

    /// Records a folder as indexed.
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the write.
    pub fn add_folder(&self, folder: &Path) -> Result<(), LibraryError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO folders (path) VALUES (?1)",
            params![folder.to_string_lossy()],
        )?;
        Ok(())
    }

    /// Returns the folders recorded with [`Library::add_folder`].
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the query.
    pub fn folders(&self) -> Result<Vec<PathBuf>, LibraryError> {
        let mut statement = self
            .conn
            .prepare("SELECT path FROM folders ORDER BY path")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(PathBuf::from)
            .collect())
    }

    /// Indexes every audio file below `folder`, recursively.
    ///
    /// Files whose size and modification time are unchanged are skipped, changed files are
    /// re-read, and files that disappeared are removed.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder cannot be scanned or the database rejects a write.
    pub fn index_folder(&mut self, folder: &Path) -> Result<IndexReport, LibraryError> {
        let files =
            scan_files(folder, true, AUDIO_EXTENSIONS).map_err(|source| LibraryError::Io {
                path: folder.to_path_buf(),
                source,
            })?;

        let mut report = IndexReport {
            scanned: files.len() as u64,
            ..IndexReport::default()
        };
        let now = unix_seconds(SystemTime::now());
        let transaction = self.conn.transaction()?;
        let mut seen: HashSet<String> = HashSet::with_capacity(files.len());

        for path in files {
            let Some(path_str) = path.to_str() else {
                report.failed += 1;
                continue;
            };
            seen.insert(path_str.to_owned());

            let Ok(metadata) = fs::metadata(&path) else {
                report.failed += 1;
                continue;
            };
            let size = i64::try_from(metadata.len()).unwrap_or(i64::MAX);
            let mtime = metadata.modified().map_or(0, unix_seconds);

            let existing: Option<(i64, i64, i64)> = transaction
                .query_row(
                    "SELECT id, size, mtime FROM files WHERE path = ?1",
                    params![path_str],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;

            match existing {
                Some((_, stored_size, stored_mtime))
                    if stored_size == size && stored_mtime == mtime =>
                {
                    report.unchanged += 1;
                }
                Some((file_id, ..)) => {
                    transaction.execute(
                        "UPDATE files SET size = ?1, mtime = ?2, indexed_at = ?3 WHERE id = ?4",
                        params![size, mtime, now, file_id],
                    )?;
                    transaction
                        .execute("DELETE FROM tracks WHERE file_id = ?1", params![file_id])?;
                    if insert_track(&transaction, file_id, &path)?.is_none() {
                        report.failed += 1;
                    }
                    report.updated += 1;
                }
                None => {
                    transaction.execute(
                        "INSERT INTO files (path, size, mtime, indexed_at) VALUES (?1, ?2, ?3, ?4)",
                        params![path_str, size, mtime, now],
                    )?;
                    let file_id = transaction.last_insert_rowid();
                    if insert_track(&transaction, file_id, &path)?.is_none() {
                        report.failed += 1;
                    }
                    report.added += 1;
                }
            }
        }

        let prefix = format!(
            "{}{}",
            folder
                .to_string_lossy()
                .trim_end_matches(std::path::MAIN_SEPARATOR),
            std::path::MAIN_SEPARATOR
        );
        let known: Vec<(i64, String)> = {
            let mut statement = transaction.prepare("SELECT id, path FROM files")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (file_id, path) in known {
            if path.starts_with(&prefix) && !seen.contains(&path) {
                transaction.execute("DELETE FROM files WHERE id = ?1", params![file_id])?;
                report.removed += 1;
            }
        }

        transaction.commit()?;
        Ok(report)
    }

    /// Returns the number of indexed tracks.
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the query.
    pub fn track_count(&self) -> Result<u64, LibraryError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// Returns tracks ordered by title, then path.
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the query.
    pub fn tracks(&self, limit: usize, offset: usize) -> Result<Vec<Track>, LibraryError> {
        let sql = format!(
            "SELECT {TRACK_COLUMNS} FROM tracks t JOIN files f ON f.id = t.file_id \
             ORDER BY COALESCE(t.title, f.path), f.path LIMIT ?1 OFFSET ?2"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(
            params![sql_integer(limit), sql_integer(offset)],
            row_to_track,
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Searches titles, artists, albums and genres.
    ///
    /// Terms match as prefixes when the full-text index is available, and as substrings
    /// otherwise. An empty query returns no results.
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the query.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>, LibraryError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }

        if self.has_fts {
            let expression = fts_query(query);
            if !expression.is_empty() {
                let sql = format!(
                    "SELECT {TRACK_COLUMNS} FROM tracks_fts \
                     JOIN tracks t ON t.id = tracks_fts.rowid \
                     JOIN files f ON f.id = t.file_id \
                     WHERE tracks_fts MATCH ?1 ORDER BY rank LIMIT ?2"
                );
                let mut statement = self.conn.prepare(&sql)?;
                let rows =
                    statement.query_map(params![expression, sql_integer(limit)], row_to_track)?;
                return Ok(rows.collect::<Result<Vec<_>, _>>()?);
            }
        }

        let sql = format!(
            "SELECT {TRACK_COLUMNS} FROM tracks t JOIN files f ON f.id = t.file_id \
             WHERE t.title LIKE ?1 ESCAPE '\\' OR t.artist LIKE ?1 ESCAPE '\\' \
                OR t.album LIKE ?1 ESCAPE '\\' OR t.album_artist LIKE ?1 ESCAPE '\\' \
                OR t.genre LIKE ?1 ESCAPE '\\' \
             ORDER BY COALESCE(t.title, f.path) LIMIT ?2"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(
            params![like_pattern(query), sql_integer(limit)],
            row_to_track,
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Returns the pictures stored for a track.
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the query.
    pub fn artwork(&self, track_id: i64) -> Result<Vec<Artwork>, LibraryError> {
        let mut statement = self.conn.prepare(
            "SELECT a.mime, a.data, ta.kind FROM artwork a \
             JOIN track_artwork ta ON ta.artwork_id = a.id \
             WHERE ta.track_id = ?1 ORDER BY ta.position",
        )?;
        let rows = statement.query_map(params![track_id], |row| {
            Ok(Artwork {
                mime: row.get(0)?,
                data: row.get(1)?,
                kind: parse_kind(&row.get::<_, String>(2)?),
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Returns the number of distinct pictures stored.
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the query.
    pub fn artwork_count(&self) -> Result<u64, LibraryError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM artwork", [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }
}

/// Inserts the track row (and its artwork) for `file_id`; `None` when metadata is unreadable.
fn insert_track(
    transaction: &Connection,
    file_id: i64,
    path: &Path,
) -> Result<Option<i64>, LibraryError> {
    let Ok(metadata) = wa_metadata::read(path) else {
        return Ok(None);
    };

    let tags = &metadata.tags;
    let properties = &metadata.properties;
    transaction.execute(
        "INSERT INTO tracks (file_id, title, artist, album, album_artist, genre, year, \
         track_number, disc_number, duration_ms, sample_rate, channels, bitrate, container) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            file_id,
            tags.title,
            tags.artists.first(),
            tags.album,
            tags.album_artist,
            tags.genres.first(),
            tags.year.map(i64::from),
            tags.track_number.map(i64::from),
            tags.disc_number.map(i64::from),
            properties
                .duration_ms
                .and_then(|value| i64::try_from(value).ok()),
            properties.sample_rate.map(i64::from),
            properties.channels.map(i64::from),
            properties.bitrate.map(i64::from),
            metadata.container,
        ],
    )?;
    let track_id = transaction.last_insert_rowid();

    for (position, picture) in metadata
        .artwork
        .iter()
        .take(MAX_ARTWORK_PER_TRACK)
        .enumerate()
    {
        let hash = format!("{:016x}", fnv1a64(&picture.data));
        transaction.execute(
            "INSERT OR IGNORE INTO artwork (hash, mime, data) VALUES (?1, ?2, ?3)",
            params![hash, picture.mime, picture.data],
        )?;
        let artwork_id: i64 = transaction.query_row(
            "SELECT id FROM artwork WHERE hash = ?1",
            params![hash],
            |row| row.get(0),
        )?;
        transaction.execute(
            "INSERT INTO track_artwork (track_id, artwork_id, position, kind) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                track_id,
                artwork_id,
                i64::try_from(position).unwrap_or(i64::MAX),
                kind_name(picture.kind)
            ],
        )?;
    }

    Ok(Some(track_id))
}

/// Converts a row limit into the integer type SQL expects.
fn sql_integer(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn row_to_track(row: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        path: PathBuf::from(row.get::<_, String>(1)?),
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        album_artist: row.get(5)?,
        genre: row.get(6)?,
        year: opt_u32(row.get(7)?),
        track_number: opt_u32(row.get(8)?),
        disc_number: opt_u32(row.get(9)?),
        duration_ms: opt_u64(row.get(10)?),
        sample_rate: opt_u32(row.get(11)?),
        channels: opt_u16(row.get(12)?),
        bitrate: opt_u32(row.get(13)?),
        container: row.get(14)?,
    })
}

/// SQLite integers are signed; values that do not fit are treated as absent.
fn opt_u32(value: Option<i64>) -> Option<u32> {
    value.and_then(|value| u32::try_from(value).ok())
}

fn opt_u16(value: Option<i64>) -> Option<u16> {
    value.and_then(|value| u16::try_from(value).ok())
}

fn opt_u64(value: Option<i64>) -> Option<u64> {
    value.and_then(|value| u64::try_from(value).ok())
}

/// Builds an FTS5 prefix query from free text.
fn fts_query(query: &str) -> String {
    query
        .split_whitespace()
        .map(|term| {
            term.chars()
                .filter(|character| character.is_alphanumeric())
                .collect::<String>()
        })
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Escapes a query for use with `LIKE ... ESCAPE '\'`.
fn like_pattern(query: &str) -> String {
    let escaped = query
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

const fn kind_name(kind: ArtworkKind) -> &'static str {
    match kind {
        ArtworkKind::FrontCover => "front",
        ArtworkKind::BackCover => "back",
        ArtworkKind::Other => "other",
    }
}

fn parse_kind(name: &str) -> ArtworkKind {
    match name {
        "front" => ArtworkKind::FrontCover,
        "back" => ArtworkKind::BackCover,
        _ => ArtworkKind::Other,
    }
}

/// FNV-1a 64-bit hash, used to deduplicate stored pictures.
fn fnv1a64(data: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn unix_seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_secs()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{fnv1a64, fts_query, like_pattern};

    #[test]
    fn fnv_matches_known_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(fnv1a64(b"a"), fnv1a64(b"b"));
    }

    #[test]
    fn fts_queries_are_prefix_terms() {
        assert_eq!(fts_query("blue"), "\"blue\"*");
        assert_eq!(fts_query("blue skies"), "\"blue\"* AND \"skies\"*");
        assert_eq!(fts_query("  "), "");
        assert_eq!(fts_query("!!!"), "");
    }

    #[test]
    fn like_patterns_escape_wildcards() {
        assert_eq!(like_pattern("plain"), "%plain%");
        assert_eq!(like_pattern("50%"), "%50\\%%");
        assert_eq!(like_pattern("a_b"), "%a\\_b%");
        assert_eq!(like_pattern("back\\slash"), "%back\\\\slash%");
    }
}
