//! XML playlist formats: XSPF, B4S, WPL and ASX.
//!
//! All four are read with `roxmltree`. XSPF is also written, because it is the format the
//! player uses for playlists that must carry titles and durations losslessly. The other
//! three are read-only: they are legacy interchange formats.

use crate::error::PlaylistError;
use crate::playlist::Playlist;
use std::fmt::Write as _;
use std::path::Path;

/// Parses XSPF content.
///
/// Locations may be `file://` URLs, absolute paths or paths relative to the playlist.
pub(super) fn parse_xspf(
    text: &str,
    base: &Path,
    origin: &Path,
) -> Result<Playlist, PlaylistError> {
    let document = parse_xml(text, origin)?;
    let mut playlist = Playlist::new();

    for track in elements(&document, "track") {
        let Some(location) = child_text(track, "location") else {
            continue;
        };
        let path = resolve_location(base, location);
        let title = child_text(track, "title").map(str::to_owned);
        let length_ms = child_text(track, "duration").and_then(|value| value.trim().parse().ok());
        playlist.push_entry(path, title, length_ms);
    }

    Ok(playlist)
}

/// Renders a playlist as XSPF content.
pub(super) fn write_xspf(playlist: &Playlist, base: &Path) -> String {
    let mut text = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <playlist version=\"1\" xmlns=\"http://xspf.org/ns/0/\">\n  <trackList>\n",
    );

    for entry in playlist.iter() {
        text.push_str("    <track>\n");
        let _ = writeln!(
            text,
            "      <location>{}</location>",
            escape_xml(&location_for(base, &entry.path))
        );
        if let Some(title) = &entry.title {
            let _ = writeln!(text, "      <title>{}</title>", escape_xml(title));
        }
        if let Some(length_ms) = entry.length_ms {
            let _ = writeln!(text, "      <duration>{length_ms}</duration>");
        }
        text.push_str("    </track>\n");
    }

    text.push_str("  </trackList>\n</playlist>\n");
    text
}

/// Parses Winamp 3 (B4S) content.
pub(super) fn parse_b4s(text: &str, base: &Path, origin: &Path) -> Result<Playlist, PlaylistError> {
    let document = parse_xml(text, origin)?;
    let mut playlist = Playlist::new();

    for entry in elements(&document, "entry") {
        let Some(playstring) = entry.attribute("Playstring") else {
            continue;
        };
        let path = resolve_location(base, playstring.strip_prefix("file:").unwrap_or(playstring));
        let title = child_text(entry, "Name").map(str::to_owned);
        let length_ms = child_text(entry, "Length").and_then(|value| value.trim().parse().ok());
        playlist.push_entry(path, title, length_ms);
    }

    Ok(playlist)
}

/// Parses Windows Media Player (WPL) content.
pub(super) fn parse_wpl(text: &str, base: &Path, origin: &Path) -> Result<Playlist, PlaylistError> {
    let document = parse_xml(text, origin)?;
    let mut playlist = Playlist::new();

    for media in elements(&document, "media") {
        let Some(source) = media.attribute("src") else {
            continue;
        };
        playlist.push(resolve_location(base, source));
    }

    Ok(playlist)
}

/// Parses ASX content.
pub(super) fn parse_asx(text: &str, base: &Path, origin: &Path) -> Result<Playlist, PlaylistError> {
    let document = parse_xml(text, origin)?;
    let mut playlist = Playlist::new();

    for entry in elements(&document, "entry") {
        let Some(reference) = child_element(entry, "ref") else {
            continue;
        };
        let Some(href) = reference.attribute("href") else {
            continue;
        };
        let title = child_text(entry, "title").map(str::to_owned);
        playlist.push_entry(resolve_location(base, href), title, None);
    }

    Ok(playlist)
}

fn parse_xml<'a>(text: &'a str, origin: &Path) -> Result<roxmltree::Document<'a>, PlaylistError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    roxmltree::Document::parse(text).map_err(|err| PlaylistError::Malformed {
        path: origin.to_path_buf(),
        reason: format!("invalid XML: {err}"),
    })
}

/// Iterates over elements with the given local name, ignoring namespaces.
fn elements<'a, 'input>(
    document: &'a roxmltree::Document<'input>,
    name: &'a str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> + 'a {
    document
        .descendants()
        .filter(move |node| node.is_element() && node.tag_name().name() == name)
}

fn child_element<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

fn child_text<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    child_element(node, name)
        .and_then(|child| child.text())
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// Turns a playlist location into a path, resolving relative entries against `base`.
fn resolve_location(base: &Path, location: &str) -> std::path::PathBuf {
    let decoded = percent_decode(location.trim());
    // `file:///music/a.flac` must keep the leading slash of the absolute path, so the
    // two-slash prefix is stripped first; `file:` covers the relative form.
    let without_scheme = decoded
        .strip_prefix("file://")
        .or_else(|| decoded.strip_prefix("file:"))
        .unwrap_or(&decoded);

    // `file:///C:/music` on Windows keeps a leading slash before the drive letter.
    let trimmed = if without_scheme.len() > 2
        && without_scheme.starts_with('/')
        && without_scheme.as_bytes()[1].is_ascii_alphabetic()
        && without_scheme.as_bytes()[2] == b':'
    {
        &without_scheme[1..]
    } else {
        without_scheme
    };

    // A drive-letter path is absolute on Windows even though it is not on this platform;
    // keeping it verbatim preserves what the playlist said instead of inventing a path.
    let has_drive_letter = trimmed.len() > 1
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':';

    let path = Path::new(trimmed);
    if path.is_absolute() || has_drive_letter {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

/// Renders a path as a location: entries below the playlist become relative, other
/// absolute paths become `file://` URLs.
fn location_for(base: &Path, path: &Path) -> String {
    let stored = super::formats::stored_path(base, path);
    let stored_path = Path::new(&stored);
    if stored_path.is_absolute() {
        let normalised = stored.replace('\\', "/");
        if normalised.starts_with('/') {
            format!("file://{}", percent_encode(&normalised))
        } else {
            format!("file:///{normalised}")
        }
    } else {
        percent_encode(&stored)
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low)
                && let Ok(byte) = u8::try_from(high * 16 + low)
            {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(byte as char);
            }
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::{parse_asx, parse_b4s, parse_wpl, parse_xspf, write_xspf};
    use crate::playlist::Playlist;
    use std::path::{Path, PathBuf};

    #[test]
    fn xspf_round_trips_titles_and_durations() {
        let mut playlist = Playlist::new();
        playlist.push_entry("/music/a.flac", Some("First".to_owned()), Some(210_000));
        playlist.push("/music/b.flac");

        let text = write_xspf(&playlist, Path::new("/music"));
        let parsed = parse_xspf(&text, Path::new("/music"), Path::new("test.xspf")).expect("parse");

        assert_eq!(parsed.len(), 2);
        let first = parsed.get(0).expect("entry");
        assert_eq!(first.path, PathBuf::from("/music/a.flac"));
        assert_eq!(first.title.as_deref(), Some("First"));
        assert_eq!(first.length_ms, Some(210_000));
        assert_eq!(parsed.get(1).expect("entry").title, None);
    }

    #[test]
    fn xspf_resolves_urls_and_relative_paths() {
        let text = r#"<?xml version="1.0"?>
<playlist version="1" xmlns="http://xspf.org/ns/0/">
  <trackList>
    <track><location>file:///music/a%20b.flac</location><title>A B</title></track>
    <track><location>sub/c.ogg</location></track>
    <track><location>file:///C:/music/d.mp3</location></track>
  </trackList>
</playlist>"#;

        let parsed = parse_xspf(text, Path::new("/base"), Path::new("test.xspf")).expect("parse");

        assert_eq!(parsed.len(), 3);
        assert_eq!(
            parsed.get(0).expect("entry").path,
            PathBuf::from("/music/a b.flac")
        );
        assert_eq!(
            parsed.get(1).expect("entry").path,
            PathBuf::from("/base/sub/c.ogg")
        );
        assert_eq!(
            parsed.get(2).expect("entry").path,
            PathBuf::from("C:/music/d.mp3")
        );
    }

    #[test]
    fn b4s_entries_are_read() {
        let text = r#"<WinampXML><playlist>
  <entry Playstring="file:E:\music\a.mp3"><Name>First</Name><Length>120000</Length></entry>
  <entry Playstring="b.mp3"><Name>Second</Name></entry>
</playlist></WinampXML>"#;

        let parsed = parse_b4s(text, Path::new("/base"), Path::new("test.b4s")).expect("parse");

        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed.get(0).expect("entry").title.as_deref(),
            Some("First")
        );
        assert_eq!(parsed.get(0).expect("entry").length_ms, Some(120_000));
        assert_eq!(
            parsed.get(1).expect("entry").path,
            PathBuf::from("/base/b.mp3")
        );
    }

    #[test]
    fn wpl_media_elements_are_read_in_order() {
        let text = r#"<smil><body><seq>
  <media src="a.mp3"/>
  <media src="sub/b.mp3"/>
</seq></body></smil>"#;

        let parsed = parse_wpl(text, Path::new("/base"), Path::new("test.wpl")).expect("parse");

        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed.get(0).expect("entry").path,
            PathBuf::from("/base/a.mp3")
        );
        assert_eq!(
            parsed.get(1).expect("entry").path,
            PathBuf::from("/base/sub/b.mp3")
        );
    }

    #[test]
    fn asx_entries_are_read() {
        let text = r#"<asx version="3.0">
  <entry><ref href="a.mp3"/><title>First</title></entry>
  <entry><ref href="b.mp3"/></entry>
</asx>"#;

        let parsed = parse_asx(text, Path::new("/base"), Path::new("test.asx")).expect("parse");

        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed.get(0).expect("entry").title.as_deref(),
            Some("First")
        );
        assert_eq!(
            parsed.get(1).expect("entry").path,
            PathBuf::from("/base/b.mp3")
        );
    }

    #[test]
    fn invalid_xml_is_malformed() {
        let err =
            parse_xspf("<playlist>", Path::new(""), Path::new("test.xspf")).expect_err("must fail");

        assert!(err.to_string().contains("invalid XML"), "{err}");
    }

    #[test]
    fn special_characters_survive_a_round_trip() {
        let mut playlist = Playlist::new();
        playlist.push_entry(
            "/music/ünïcode & <odd>.flac",
            Some("T & <t>".to_owned()),
            None,
        );

        let text = write_xspf(&playlist, Path::new("/music"));
        let parsed = parse_xspf(&text, Path::new("/music"), Path::new("test.xspf")).expect("parse");

        assert_eq!(
            parsed.get(0).expect("entry").path,
            PathBuf::from("/music/ünïcode & <odd>.flac")
        );
        assert_eq!(
            parsed.get(0).expect("entry").title.as_deref(),
            Some("T & <t>")
        );
    }
}
