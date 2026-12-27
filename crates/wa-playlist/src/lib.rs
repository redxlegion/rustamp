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
mod xml;

pub use error::PlaylistError;
pub use formats::{Format, MAX_PLAYLIST_BYTES, load, parse_bytes, save};
pub use playlist::{Entry, Playlist, SortKey};

#[cfg(test)]
mod tests {
    use super::{Format, PlaylistError, parse_bytes};
    use std::path::PathBuf;

    #[test]
    fn m3u_bytes_yield_one_entry() {
        let playlist = parse_bytes(b"#EXTM3U\ntrack.mp3\n", Format::M3u).expect("parse");

        assert_eq!(playlist.len(), 1);
        assert_eq!(
            playlist.get(0).expect("entry").path,
            PathBuf::from("track.mp3")
        );
    }

    #[test]
    fn invalid_utf8_is_malformed() {
        let err = parse_bytes(&[0xff, 0xfe, 0x00], Format::M3u).expect_err("must fail");

        assert!(matches!(err, PlaylistError::Malformed { .. }), "{err}");
    }

    #[test]
    fn extensions_select_formats() {
        assert_eq!(Format::from_extension("pls"), Some(Format::Pls));
        assert_eq!(Format::from_extension("txt"), None);
    }
}
