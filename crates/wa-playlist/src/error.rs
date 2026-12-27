//! Errors produced while reading, writing or editing playlists.

use std::path::PathBuf;
use thiserror::Error;

/// Failure of a playlist operation.
#[derive(Debug, Error)]
pub enum PlaylistError {
    /// The playlist file could not be read or written.
    #[error("cannot access playlist {path}: {source}")]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The file format is not supported.
    #[error(
        "{path} is not a supported playlist format (supported: m3u, m3u8, pls, xspf, b4s, wpl, asx)"
    )]
    UnsupportedFormat {
        /// Path that could not be parsed.
        path: PathBuf,
    },

    /// The playlist content is malformed.
    #[error("{path} is not a valid playlist: {reason}")]
    Malformed {
        /// Path that could not be parsed.
        path: PathBuf,
        /// Why parsing failed.
        reason: String,
    },

    /// The playlist file is larger than the safety limit.
    #[error("{path} is {size} bytes (limit {limit} bytes)")]
    TooLarge {
        /// Path that could not be parsed.
        path: PathBuf,
        /// Size of the playlist file.
        size: u64,
        /// Maximum allowed file size.
        limit: u64,
    },

    /// An index was outside the playlist.
    #[error("playlist index {index} is out of range (length {length})")]
    IndexOutOfRange {
        /// Requested index.
        index: usize,
        /// Current length.
        length: usize,
    },
}
