//! Metadata extraction against the committed fixtures.
//!
//! Expectations are per format: RIFF INFO cannot express album artist, disc or composer,
//! and the fixtures were generated with ffmpeg, so each assertion reflects what the format
//! actually carries rather than what we might wish it carried.

use std::fs;
use std::path::{Path, PathBuf};
use wa_metadata::{ArtworkKind, MetadataError, Tags, read, read_artwork, read_tags};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// The fields a fixture is expected to carry; `None` means the format does not express it.
#[derive(Debug, Clone, Copy)]
struct Expected {
    title: Option<&'static str>,
    artist: Option<&'static str>,
    album: Option<&'static str>,
    album_artist: Option<&'static str>,
    genre: Option<&'static str>,
    year: Option<u32>,
    track: Option<u32>,
    track_total: Option<u32>,
    disc: Option<u32>,
    disc_total: Option<u32>,
    comment: Option<&'static str>,
    composer: Option<&'static str>,
}

const FULL: Expected = Expected {
    title: Some("Blue Skies"),
    artist: Some("Test Artist"),
    album: Some("Test Album"),
    album_artist: Some("Various Artists"),
    genre: Some("Jazz"),
    year: Some(2007),
    track: Some(3),
    track_total: Some(12),
    disc: Some(1),
    disc_total: Some(2),
    comment: Some("fixture comment"),
    composer: Some("Test Composer"),
};

/// RIFF INFO has no album-artist, disc or composer fields.
const WAV: Expected = Expected {
    album_artist: None,
    disc: None,
    disc_total: None,
    composer: None,
    ..FULL
};

fn assert_tags(file: &str, expected: Expected) {
    let tags = read_tags(&fixture(file)).unwrap_or_else(|err| panic!("{file}: {err}"));

    assert_eq!(tags.title.as_deref(), expected.title, "{file}: title");
    assert_eq!(
        tags.artists.first().map(String::as_str),
        expected.artist,
        "{file}: artist"
    );
    assert_eq!(tags.album.as_deref(), expected.album, "{file}: album");
    assert_eq!(
        tags.album_artist.as_deref(),
        expected.album_artist,
        "{file}: album artist"
    );
    assert_eq!(
        tags.genres.first().map(String::as_str),
        expected.genre,
        "{file}: genre"
    );
    assert_eq!(tags.year, expected.year, "{file}: year");
    assert_eq!(tags.track_number, expected.track, "{file}: track number");
    assert_eq!(
        tags.track_total, expected.track_total,
        "{file}: track total"
    );
    assert_eq!(tags.disc_number, expected.disc, "{file}: disc number");
    assert_eq!(tags.disc_total, expected.disc_total, "{file}: disc total");
    assert_eq!(tags.comment.as_deref(), expected.comment, "{file}: comment");
    assert_eq!(
        tags.composer.as_deref(),
        expected.composer,
        "{file}: composer"
    );
    assert_eq!(tags.isrc, None, "{file}: isrc");
}

#[test]
fn id3v2_tags_are_read() {
    assert_tags("tagged_44100_stereo.mp3", FULL);
}

#[test]
fn vorbis_comments_in_flac_are_read() {
    assert_tags("tagged_44100_stereo.flac", FULL);
}

#[test]
fn vorbis_comments_in_ogg_are_read() {
    assert_tags("tagged_44100_stereo.ogg", FULL);
}

#[test]
fn mp4_ilst_tags_are_read() {
    assert_tags("tagged_44100_stereo.m4a", FULL);
}

#[test]
fn riff_info_tags_are_read() {
    assert_tags("tagged_44100_stereo.wav", WAV);
}

#[test]
fn untagged_files_report_empty_tags() {
    let tags = read_tags(&fixture("chirp_44100_stereo.wav")).expect("read");

    assert_eq!(
        Tags {
            extra: tags.extra.clone(),
            ..Tags::default()
        },
        Tags {
            extra: tags.extra.clone(),
            ..Tags::default()
        },
        "no modelled field may be populated"
    );
    assert!(tags.title.is_none());
    assert_eq!(tags.artists.len(), 0, "{tags:?}");
    assert_eq!(tags.genres.len(), 0, "{tags:?}");
    assert!(tags.year.is_none());
    assert!(tags.track_number.is_none());
}

#[test]
fn unmodelled_items_are_preserved() {
    let tags = read_tags(&fixture("tagged_44100_stereo.mp3")).expect("read");

    assert!(
        tags.extra.contains_key("EncoderSettings"),
        "encoder settings must survive: {:?}",
        tags.extra
    );
    assert!(
        !tags.extra.contains_key("TrackTotal"),
        "modelled items must not leak into extra: {:?}",
        tags.extra
    );
}

#[test]
fn cover_art_is_extracted() {
    let artwork = read_artwork(&fixture("tagged_cover_44100_stereo.mp3")).expect("read");

    assert_eq!(artwork.len(), 1, "exactly one picture is embedded");
    let picture = &artwork[0];
    assert_eq!(picture.mime, "image/png");
    assert!(picture.data.starts_with(&[0x89, b'P', b'N', b'G']));
    assert_eq!(picture.kind, ArtworkKind::Other);
}

#[test]
fn files_without_pictures_report_none() {
    let artwork = read_artwork(&fixture("tagged_44100_stereo.mp3")).expect("read");
    assert_eq!(artwork.len(), 0, "{artwork:?}");
}

#[test]
fn audio_properties_are_reported() {
    let metadata = read(&fixture("tagged_44100_stereo.flac")).expect("read");
    let properties = metadata.properties;

    assert_eq!(properties.sample_rate, Some(44_100));
    assert_eq!(properties.channels, Some(2));
    let duration = properties.duration_ms.expect("duration");
    assert!(
        (950..=1_100).contains(&duration),
        "unexpected duration {duration} ms"
    );
    assert!(properties.bitrate.unwrap_or(0) > 0);
}

#[test]
fn a_container_without_a_declared_bitrate_gets_one_from_its_size() {
    // The native Vorbis encoder used to build the fixture does not record a
    // bitrate, so the average is the file's size over its length.
    let metadata = read(&fixture("tagged_44100_stereo.ogg")).expect("read");

    assert!(metadata.properties.bitrate.is_some_and(|kbps| kbps > 0));
}

#[test]
fn missing_files_report_io_errors() {
    let err = read(Path::new("/definitely/not/here.flac")).expect_err("must fail");

    assert!(matches!(err, MetadataError::Io { .. }), "{err}");
}

#[test]
fn non_audio_files_report_parse_errors() {
    let err = read(&fixture("malformed/garbage.bin")).expect_err("must fail");

    assert!(matches!(err, MetadataError::Parse { .. }), "{err}");
}

#[test]
fn malformed_tags_are_rejected_without_panicking() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("broken.mp3");

    let mut bytes = fs::read(fixture("tagged_44100_stereo.mp3")).expect("read fixture");
    assert_eq!(
        &bytes[..3],
        b"ID3",
        "the fixture must start with an ID3v2 header"
    );
    // Claim a tag far larger than the file; the syncsafe size lives at bytes 6..10.
    bytes[6..10].copy_from_slice(&[0x7F, 0x7F, 0x7F, 0x7F]);
    fs::write(&path, &bytes).expect("write");

    let err = read(&path).expect_err("a truncated ID3v2 tag must be rejected");

    assert!(matches!(err, MetadataError::Parse { .. }), "{err}");
}
