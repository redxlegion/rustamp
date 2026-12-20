//! Playlist model, operations and file formats.
//!
//! The model keeps one entry per track with a stable identifier; file formats (M3U, M3U8,
//! PLS) are handled by [`formats`]. Loading never loses information that the format can
//! express: titles and durations are kept, and relative paths are resolved against the
//! playlist file.

#![forbid(unsafe_code)]

mod error;
mod formats;
mod playlist;

pub use error::PlaylistError;
pub use formats::{load, save, scan_directory};
pub use playlist::{Entry, Playlist, SortKey};
