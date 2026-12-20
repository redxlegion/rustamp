//! Failure of a media library operation.

use std::path::PathBuf;
use thiserror::Error;

/// Errors produced by the media library.
#[derive(Debug, Error)]
pub enum LibraryError {
    /// The database rejected an operation.
    #[error("library database error: {0}")]
    Database(#[from] rusqlite::Error),

    /// A file or directory could not be accessed.
    #[error("cannot access {path}: {source}")]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The database was written by a newer build.
    #[error("the library schema version {found} is newer than this build supports ({supported})")]
    UnsupportedSchema {
        /// Version found in the database.
        found: u32,
        /// Highest version this build knows.
        supported: u32,
    },
}
