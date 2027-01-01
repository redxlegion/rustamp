//! Playlist file formats and directory scanning.

use crate::error::PlaylistError;
use crate::playlist::Playlist;
use std::fmt::Write as _;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The origin reported in errors that concern bytes rather than a file.
const BYTES_ORIGIN: &str = "<bytes>";

/// One entry while a PLS file is being parsed.
struct PlsEntry {
    index: u32,
    file: Option<String>,
    title: Option<String>,
    length_ms: Option<u64>,
}

/// A playlist file format.
///
/// The variants cover every format the player reads; the extensions that select them
/// are listed in [`Format::from_extension`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// The M3U format, also written by the M3U8 extension.
    M3u,
    /// The PLS format.
    Pls,
    /// The XSPF format.
    Xspf,
    /// The B4S format.
    B4s,
    /// The WPL format.
    Wpl,
    /// The ASX format.
    Asx,
}

impl Format {
    /// Returns the format the file extension `ext` selects.
    ///
    /// The extension is matched without its dot and without regard to case.
    pub fn from_extension(ext: &str) -> Option<Format> {
        match ext.to_ascii_lowercase().as_str() {
            "m3u" | "m3u8" => Some(Format::M3u),
            "pls" => Some(Format::Pls),
            "xspf" => Some(Format::Xspf),
            "b4s" => Some(Format::B4s),
            "wpl" => Some(Format::Wpl),
            "asx" => Some(Format::Asx),
            _ => None,
        }
    }
}

/// The largest playlist file that is read from disk, in bytes.
pub const MAX_PLAYLIST_BYTES: u64 = 32 * 1024 * 1024;

/// Reads a playlist file, choosing the format from its extension.
///
/// Relative entry paths are resolved against the directory holding the playlist.
///
/// A file larger than [`MAX_PLAYLIST_BYTES`] is refused before it is read, so
/// a hostile playlist cannot exhaust the memory of the machine.
///
/// # Errors
///
/// Returns an error when the file cannot be read, uses an unsupported extension, or is
/// malformed.
pub fn load(path: &Path) -> Result<Playlist, PlaylistError> {
    let bytes = read_playlist(path)?;
    let text = String::from_utf8(bytes).map_err(|err| PlaylistError::Malformed {
        path: path.to_path_buf(),
        reason: format!("the file is not valid UTF-8 ({err})"),
    })?;

    let format = Format::from_extension(extension(path).as_deref().unwrap_or_default())
        .ok_or_else(|| PlaylistError::UnsupportedFormat {
            path: path.to_path_buf(),
        })?;

    let base = path.parent().unwrap_or_else(|| Path::new(""));
    parse_text(&text, format, base, path)
}

/// Reads a playlist file, refusing a file that is larger than
/// [`MAX_PLAYLIST_BYTES`].
fn read_playlist(path: &Path) -> Result<Vec<u8>, PlaylistError> {
    let size = fs::metadata(path)
        .map_err(|source| PlaylistError::Io {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    if size > MAX_PLAYLIST_BYTES {
        return Err(PlaylistError::TooLarge {
            path: path.to_path_buf(),
            size,
            limit: MAX_PLAYLIST_BYTES,
        });
    }
    // The read itself is limited, so a file that grows while it is read
    // cannot fill the memory either.
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|source| PlaylistError::Io {
            path: path.to_path_buf(),
            source,
        })?
        .take(MAX_PLAYLIST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| PlaylistError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    let read = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if read > MAX_PLAYLIST_BYTES {
        return Err(PlaylistError::TooLarge {
            path: path.to_path_buf(),
            size: read,
            limit: MAX_PLAYLIST_BYTES,
        });
    }
    Ok(bytes)
}

/// Parses playlist content of a known format from `bytes`.
///
/// The content is decoded as UTF-8 and a byte-order mark is ignored. Relative entry
/// paths are kept as they are, because bytes carry no directory to resolve them
/// against.
///
/// # Errors
///
/// Returns an error when the bytes are not valid UTF-8 or the content is malformed.
pub fn parse_bytes(bytes: &[u8], format: Format) -> Result<Playlist, PlaylistError> {
    let text = std::str::from_utf8(bytes).map_err(|err| PlaylistError::Malformed {
        path: PathBuf::from(BYTES_ORIGIN),
        reason: format!("the content is not valid UTF-8 ({err})"),
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    parse_text(text, format, Path::new(""), Path::new(BYTES_ORIGIN))
}

/// Parses playlist content of a known format.
///
/// `base` resolves relative entry paths and `origin` names the source in errors.
fn parse_text(
    text: &str,
    format: Format,
    base: &Path,
    origin: &Path,
) -> Result<Playlist, PlaylistError> {
    match format {
        Format::M3u => parse_m3u(text, base, origin),
        Format::Pls => parse_pls(text, base, origin),
        Format::Xspf => super::xml::parse_xspf(text, base, origin),
        Format::B4s => super::xml::parse_b4s(text, base, origin),
        Format::Wpl => super::xml::parse_wpl(text, base, origin),
        Format::Asx => super::xml::parse_asx(text, base, origin),
    }
}

/// Writes `playlist` to `path`, choosing the format from its extension.
///
/// # Errors
///
/// Returns an error when the extension is unsupported or the file cannot be written.
pub fn save(path: &Path, playlist: &Playlist) -> Result<(), PlaylistError> {
    let base = path.parent().unwrap_or_else(|| Path::new(""));
    let text = match Format::from_extension(extension(path).as_deref().unwrap_or_default()) {
        Some(Format::M3u) => write_m3u(playlist, base),
        Some(Format::Pls) => write_pls(playlist, base),
        Some(Format::Xspf) => super::xml::write_xspf(playlist, base),
        _ => {
            return Err(PlaylistError::UnsupportedFormat {
                path: path.to_path_buf(),
            });
        }
    };

    fs::write(path, text).map_err(|source| PlaylistError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// The length of a track in milliseconds, if the seconds are a length.
///
/// A playlist may name a duration that does not fit in milliseconds. The
/// number is then meaningless, and the length of the track is unknown.
fn length_ms(seconds: u64) -> Option<u64> {
    seconds.checked_mul(1_000)
}

/// Parses M3U or M3U8 content.
fn parse_m3u(text: &str, base: &Path, origin: &Path) -> Result<Playlist, PlaylistError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut playlist = Playlist::new();
    let mut pending: Option<(Option<String>, Option<u64>)> = None;

    for (number, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let (duration, title) = rest.split_once(',').unwrap_or((rest, ""));
            let seconds: u64 = duration
                .trim()
                .parse()
                .map_err(|_| PlaylistError::Malformed {
                    path: origin.to_path_buf(),
                    reason: format!(
                        "line {}: #EXTINF duration {duration:?} is not a number",
                        number + 1
                    ),
                })?;
            let title = title.trim();
            pending = Some((
                (!title.is_empty()).then(|| title.to_owned()),
                length_ms(seconds),
            ));
            continue;
        }

        if line.starts_with('#') {
            continue;
        }

        let (title, length_ms) = pending.take().unwrap_or((None, None));
        playlist.push_entry(resolve(base, line), title, length_ms);
    }

    Ok(playlist)
}

/// Renders a path for storage: relative to the playlist when the entry lives below it.
///
/// Playlists written this way stay valid when the music folder moves with them.
pub(super) fn stored_path(base: &Path, path: &Path) -> String {
    path.strip_prefix(base).map_or_else(
        |_| path.to_string_lossy().into_owned(),
        |relative| relative.to_string_lossy().into_owned(),
    )
}

/// Renders a playlist as M3U content.
fn write_m3u(playlist: &Playlist, base: &Path) -> String {
    let mut text = String::from("#EXTM3U\n");
    for entry in playlist.iter() {
        if entry.length_ms.is_some() || entry.title.is_some() {
            let seconds = entry.length_ms.unwrap_or(0) / 1_000;
            let title = entry.title.clone().unwrap_or_default();
            writeln!(text, "#EXTINF:{seconds},{title}").expect("writing to a String cannot fail");
        }
        writeln!(text, "{}", stored_path(base, &entry.path))
            .expect("writing to a String cannot fail");
    }
    text
}

/// Parses PLS content.
fn parse_pls(text: &str, base: &Path, origin: &Path) -> Result<Playlist, PlaylistError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries: Vec<PlsEntry> = Vec::new();

    for (number, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('[') || line.starts_with(';') {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            return Err(PlaylistError::Malformed {
                path: origin.to_path_buf(),
                reason: format!("line {}: expected key=value, found {line:?}", number + 1),
            });
        };

        let key = key.trim();
        let value = value.trim();
        let Some(digits) = key
            .strip_prefix("File")
            .or_else(|| key.strip_prefix("Title"))
            .or_else(|| key.strip_prefix("Length"))
        else {
            continue;
        };
        let index: u32 = digits.parse().map_err(|_| PlaylistError::Malformed {
            path: origin.to_path_buf(),
            reason: format!(
                "line {}: {key:?} does not end in an entry number",
                number + 1
            ),
        })?;

        if !entries.iter().any(|entry| entry.index == index) {
            entries.push(PlsEntry {
                index,
                file: None,
                title: None,
                length_ms: None,
            });
        }
        let slot = entries
            .iter_mut()
            .find(|entry| entry.index == index)
            .expect("the entry was just inserted");

        if key.starts_with("File") {
            if value.is_empty() {
                return Err(PlaylistError::Malformed {
                    path: origin.to_path_buf(),
                    reason: format!("line {}: {key} has no value", number + 1),
                });
            }
            slot.file = Some(value.to_owned());
        } else if key.starts_with("Title") {
            slot.title = Some(value.to_owned());
        } else if let Ok(seconds) = value.parse::<u64>() {
            slot.length_ms = length_ms(seconds);
        }
    }

    entries.sort_by_key(|entry| entry.index);

    let mut playlist = Playlist::new();
    for entry in entries {
        let Some(file) = entry.file else {
            continue;
        };
        playlist.push_entry(resolve(base, &file), entry.title, entry.length_ms);
    }

    Ok(playlist)
}

/// Renders a playlist as PLS content.
fn write_pls(playlist: &Playlist, base: &Path) -> String {
    let mut text = String::from("[playlist]\n");
    for (index, entry) in playlist.iter().enumerate() {
        let number = index + 1;
        writeln!(text, "File{number}={}", stored_path(base, &entry.path))
            .expect("writing to a String cannot fail");
        if let Some(title) = &entry.title {
            writeln!(text, "Title{number}={title}").expect("writing to a String cannot fail");
        }
        if let Some(length_ms) = entry.length_ms {
            writeln!(text, "Length{number}={}", length_ms / 1_000)
                .expect("writing to a String cannot fail");
        }
    }
    writeln!(text, "NumberOfEntries={}\nVersion=2", playlist.len())
        .expect("writing to a String cannot fail");
    text
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
}

/// Resolves an entry path against the directory holding the playlist.
fn resolve(base: &Path, entry: &str) -> PathBuf {
    let path = Path::new(entry);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_PLAYLIST_BYTES, load, parse_m3u, parse_pls, save, write_m3u, write_pls};
    use crate::error::PlaylistError;
    use std::fs;
    use std::path::Path as _Path;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_playlist_file_that_is_too_large_is_refused_before_it_is_read() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("huge.m3u");
        // A sparse file: it has the size of a huge playlist without taking
        // the disk space.
        let file = fs::File::create(&path).expect("create the playlist");
        file.set_len(MAX_PLAYLIST_BYTES + 1)
            .expect("size the playlist");
        drop(file);

        let error = load(&path).expect_err("a huge playlist must be refused");
        assert!(
            matches!(error, PlaylistError::TooLarge { size, .. } if size == MAX_PLAYLIST_BYTES + 1),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn m3u_round_trips_titles_and_lengths() {
        let mut playlist = crate::playlist::Playlist::new();
        playlist.push_entry("/music/a.flac", Some("First".to_owned()), Some(210_000));
        playlist.push("/music/b.flac");

        let text = write_m3u(&playlist, _Path::new("/music"));
        let parsed = parse_m3u(&text, Path::new("/music"), Path::new("test.m3u")).expect("parse");

        assert_eq!(parsed.len(), 2);
        let first = parsed.get(0).expect("entry");
        assert_eq!(first.path, PathBuf::from("/music/a.flac"));
        assert_eq!(first.title.as_deref(), Some("First"));
        assert_eq!(first.length_ms, Some(210_000));
        assert_eq!(parsed.get(1).expect("entry").title, None);
    }

    #[test]
    fn m3u_resolves_relative_paths_and_skips_comments() {
        let text = "#EXTM3U\n# a comment\n\n#EXTINF:90,Relative\nsub/track.ogg\n/abs/track.ogg\n";
        let parsed = parse_m3u(text, Path::new("/base"), Path::new("test.m3u")).expect("parse");

        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed.get(0).expect("entry").path,
            PathBuf::from("/base/sub/track.ogg")
        );
        assert_eq!(parsed.get(0).expect("entry").length_ms, Some(90_000));
        assert_eq!(
            parsed.get(1).expect("entry").path,
            PathBuf::from("/abs/track.ogg")
        );
    }

    #[test]
    fn m3u_tolerates_a_utf8_byte_order_mark() {
        let text = "\u{feff}#EXTM3U\ntrack.flac\n";
        let parsed = parse_m3u(text, Path::new(""), Path::new("test.m3u")).expect("parse");

        assert_eq!(parsed.len(), 1);
        assert_eq!(
            parsed.get(0).expect("entry").path,
            PathBuf::from("track.flac")
        );
    }

    #[test]
    fn a_duration_that_does_not_fit_in_milliseconds_is_unknown() {
        // The fuzzer found this: a duration of 2^61 seconds does not fit in
        // milliseconds, and the multiplication used to overflow.
        let text = "#EXTM3U\n#EXTINF:2049638230412171746,Title\ntrack.mp3\n";
        let parsed = parse_m3u(text, Path::new(""), Path::new("test.m3u")).expect("parse");

        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed.get(0).expect("entry").length_ms, None);

        let text = "[playlist]\nFile1=track.mp3\nLength1=2049638230412171746\n";
        let parsed = parse_pls(text, Path::new(""), Path::new("test.pls")).expect("parse");

        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed.get(0).expect("entry").length_ms, None);
    }

    #[test]
    fn m3u_rejects_a_broken_extinf() {
        let err = parse_m3u(
            "#EXTINF:not-a-number,Title\ntrack.flac\n",
            Path::new(""),
            Path::new("test.m3u"),
        )
        .expect_err("must fail");

        assert!(matches!(err, PlaylistError::Malformed { .. }), "{err}");
        assert!(err.to_string().contains("#EXTINF"));
    }

    #[test]
    fn pls_round_trips_and_orders_entries() {
        let mut playlist = crate::playlist::Playlist::new();
        playlist.push_entry("/music/a.flac", Some("First".to_owned()), Some(120_000));
        playlist.push("/music/b.flac");

        let text = write_pls(&playlist, _Path::new("/music"));
        let parsed = parse_pls(&text, Path::new("/music"), Path::new("test.pls")).expect("parse");

        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed.get(0).expect("entry").title.as_deref(),
            Some("First")
        );
        assert_eq!(parsed.get(0).expect("entry").length_ms, Some(120_000));
        assert_eq!(
            parsed.get(1).expect("entry").path,
            PathBuf::from("/music/b.flac")
        );
    }

    #[test]
    fn pls_rejects_malformed_lines() {
        let err = parse_pls(
            "[playlist]\nthis is not a pair\n",
            Path::new(""),
            Path::new("test.pls"),
        )
        .expect_err("must fail");
        assert!(matches!(err, PlaylistError::Malformed { .. }), "{err}");

        let err = parse_pls("[playlist]\nFile1=\n", Path::new(""), Path::new("test.pls"))
            .expect_err("must fail");
        assert!(err.to_string().contains("has no value"));
    }

    #[test]
    fn files_round_trip_through_disk() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("playlist.m3u");

        let mut playlist = crate::playlist::Playlist::new();
        playlist.push_entry("a.flac", Some("A".to_owned()), Some(1_000));
        save(&path, &playlist).expect("save");

        let loaded = load(&path).expect("load");

        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded.get(0).expect("entry").path,
            dir.path().join("a.flac")
        );
        assert_eq!(loaded.get(0).expect("entry").title.as_deref(), Some("A"));
    }

    #[test]
    fn an_entry_outside_the_playlist_directory_is_parsed_but_never_touched() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = dir.path().join("music");
        fs::create_dir(&base).expect("create the music directory");
        let playlist = base.join("list.m3u");
        // The relative entry leaves the directory holding the playlist: it
        // names a file in the parent of the temporary directory.
        let escape = dir.path().parent().expect("parent").join("escape.txt");
        let escape_existed = escape.exists();
        // The absolute entry names a file outside the playlist directory as
        // well.
        let absolute = dir.path().join("absolute.txt");
        fs::write(
            &playlist,
            format!("#EXTM3U\n../../escape.txt\n{}\n", absolute.display()),
        )
        .expect("write the playlist");

        // The playlist loads: the entries are offered for playback.
        let parsed = load(&playlist).expect("load");
        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed.get(0).expect("entry").path,
            base.join("../../escape.txt")
        );
        assert_eq!(parsed.get(1).expect("entry").path, absolute);

        // The entries were not resolved against the filesystem: the paths
        // still carry the `..` and the path is not the one the entry names.
        assert!(
            parsed
                .get(0)
                .expect("entry")
                .path
                .components()
                .any(|component| component.as_os_str() == ".."),
            "the entry was resolved against the filesystem"
        );

        // Nothing outside the playlist directory was opened or created: the
        // file the relative entry names was not brought into being, and the
        // file the absolute entry names does not exist at all.
        assert_eq!(
            escape.exists(),
            escape_existed,
            "the parser created a file outside the playlist directory"
        );
        assert!(!absolute.exists());
    }

    #[test]
    fn unsupported_extensions_are_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("playlist.cue");
        fs::write(&path, "TITLE \"x\"\n").expect("write");

        assert!(matches!(
            load(&path),
            Err(PlaylistError::UnsupportedFormat { .. })
        ));
        assert!(matches!(
            save(&path, &crate::playlist::Playlist::new()),
            Err(PlaylistError::UnsupportedFormat { .. })
        ));
    }

    #[test]
    fn non_utf8_content_is_malformed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("playlist.m3u");
        fs::write(&path, [0xff, 0xfe, 0x00]).expect("write");

        assert!(matches!(load(&path), Err(PlaylistError::Malformed { .. })));
    }
}
