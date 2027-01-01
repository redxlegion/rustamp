//! Tag, artwork and audio-property reading.
//!
//! One implementation covers every tag format the pure-Rust stack supports (ID3v1/ID3v2,
//! APEv2, Vorbis comments, MP4 `ilst`, RIFF INFO) through `lofty`
//! ([ADR-0006](../../../docs/architecture/adr/0006-metadata-lofty.md)).
//!
//! Normalisation rules are ours, not lofty's: values are trimmed, empty values are
//! dropped, multi-value fields keep their order, and items the schema does not model are
//! preserved in [`Tags::extra`] so nothing is silently lost. Writing tags is not part of
//! this milestone.

#![forbid(unsafe_code)]

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::tag::{ItemKey, ItemValue, Tag};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use thiserror::Error;

/// The path reported in errors that concern bytes rather than a file.
const BYTES_PATH: &str = "<bytes>";

/// Failure to read metadata from a file.
#[derive(Debug, Error)]
pub enum MetadataError {
    /// The file could not be opened.
    #[error("cannot open {path}: {source}")]
    Io {
        /// File that could not be opened.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The file has no readable metadata.
    #[error("{path} has no readable metadata: {reason}")]
    Parse {
        /// File that could not be parsed.
        path: PathBuf,
        /// Why parsing failed.
        reason: String,
    },

    /// The tags could not be written.
    #[error("cannot write the tags of {path}: {reason}")]
    Write {
        /// File whose tags could not be written.
        path: PathBuf,
        /// Why writing failed.
        reason: String,
    },
}

/// Normalised tag values.
///
/// Every field is optional or a list: a file may carry no tags at all, and a tag format
/// may express a field we do not model, in which case it appears in [`Tags::extra`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
    /// Track title.
    pub title: Option<String>,
    /// Track artists, in the order the file lists them.
    pub artists: Vec<String>,
    /// Album title.
    pub album: Option<String>,
    /// Album artist.
    pub album_artist: Option<String>,
    /// Genres, in the order the file lists them.
    pub genres: Vec<String>,
    /// Release year.
    pub year: Option<u32>,
    /// Track number within the album.
    pub track_number: Option<u32>,
    /// Number of tracks on the album, when the file states it.
    pub track_total: Option<u32>,
    /// Disc number within the release.
    pub disc_number: Option<u32>,
    /// Number of discs, when the file states it.
    pub disc_total: Option<u32>,
    /// Free-form comment.
    pub comment: Option<String>,
    /// Composer.
    pub composer: Option<String>,
    /// International Standard Recording Code.
    pub isrc: Option<String>,
    /// Items the schema does not model, keyed by lofty's item-key name.
    pub extra: BTreeMap<String, Vec<String>>,
    /// ReplayGain track/album gain and peak, when the file states them.
    pub replay_gain: ReplayGain,
}

impl Tags {
    /// Returns `true` when the file carried no tags at all.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// ReplayGain values from `REPLAYGAIN_*` items.
///
/// Gains are decibels, peaks are linear amplitudes clamped to `0.0..=1.0`.
/// A field stays `None` when the item is absent or its value does not parse
/// as a finite number.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReplayGain {
    /// Track gain in decibels.
    pub track_gain_db: Option<f32>,
    /// Album gain in decibels.
    pub album_gain_db: Option<f32>,
    /// Track peak, a linear amplitude in `0.0..=1.0`.
    pub track_peak: Option<f32>,
    /// Album peak, a linear amplitude in `0.0..=1.0`.
    pub album_peak: Option<f32>,
}

/// What an embedded picture represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkKind {
    /// Front cover.
    FrontCover,
    /// Back cover.
    BackCover,
    /// Any other picture type.
    Other,
}

/// An embedded picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artwork {
    /// What the picture represents.
    pub kind: ArtworkKind,
    /// MIME type inferred from the image data.
    pub mime: String,
    /// Raw image bytes.
    pub data: Vec<u8>,
}

/// Audio properties reported by the container.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AudioProperties {
    /// Duration in milliseconds.
    pub duration_ms: Option<u64>,
    /// Sample rate in hertz.
    pub sample_rate: Option<u32>,
    /// Channel count.
    pub channels: Option<u16>,
    /// Bitrate in kilobits per second.
    pub bitrate: Option<u32>,
}

/// Everything the metadata layer reads from one file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileMetadata {
    /// Normalised tags.
    pub tags: Tags,
    /// Embedded pictures.
    pub artwork: Vec<Artwork>,
    /// Audio properties.
    pub properties: AudioProperties,
    /// Container format reported by the file, for example `Flac` or `Mpeg`.
    pub container: Option<String>,
}

/// Reads tags, artwork and audio properties from `path` in one pass.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or carries no readable metadata.
pub fn read(path: &Path) -> Result<FileMetadata, MetadataError> {
    let file = File::open(path).map_err(|source| MetadataError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    read_from(BufReader::new(file), path)
}

/// Reads tags, artwork and audio properties from `bytes` in one pass.
///
/// The container is detected from the content, so the bytes need no file name.
///
/// # Errors
///
/// Returns an error when the bytes carry no readable metadata.
pub fn read_bytes(bytes: &[u8]) -> Result<FileMetadata, MetadataError> {
    read_from(BufReader::new(Cursor::new(bytes)), Path::new(BYTES_PATH))
}

/// Probes a reader and extracts everything the metadata layer reports.
///
/// `path` names the source in errors; it is the file path for `read` and
/// [`BYTES_PATH`] for [`read_bytes`].
fn read_from<R: Read + Seek>(mut reader: R, path: &Path) -> Result<FileMetadata, MetadataError> {
    // The size of the source, for a bitrate the container does not declare.
    let size = reader.seek(SeekFrom::End(0)).unwrap_or(0);
    let _ = reader.seek(SeekFrom::Start(0));
    let tagged = lofty::probe::Probe::new(reader)
        .guess_file_type()
        .map_err(|err| MetadataError::Parse {
            path: path.to_path_buf(),
            reason: err.to_string(),
        })?
        .read()
        .map_err(|err| MetadataError::Parse {
            path: path.to_path_buf(),
            reason: err.to_string(),
        })?;

    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    Ok(FileMetadata {
        tags: tag.map(extract_tags).unwrap_or_default(),
        artwork: tag.map(extract_artwork).unwrap_or_default(),
        properties: extract_properties(tagged.properties(), size),
        container: Some(format!("{:?}", tagged.file_type())),
    })
}

/// Reads only the audio properties of `path`.
///
/// The tags and the pictures of the file are not read, so a file with a
/// large cover is read quickly.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or carries no readable metadata.
pub fn read_properties(path: &Path) -> Result<AudioProperties, MetadataError> {
    let file = File::open(path).map_err(|source| MetadataError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let size = file.metadata().map_or(0, |metadata| metadata.len());
    let tagged = lofty::probe::Probe::new(BufReader::new(file))
        .guess_file_type()
        .map_err(|err| MetadataError::Parse {
            path: path.to_path_buf(),
            reason: err.to_string(),
        })?
        .read()
        .map_err(|err| MetadataError::Parse {
            path: path.to_path_buf(),
            reason: err.to_string(),
        })?;
    Ok(extract_properties(tagged.properties(), size))
}

/// Reads only the tags of `path`.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or carries no readable metadata.
pub fn read_tags(path: &Path) -> Result<Tags, MetadataError> {
    read(path).map(|metadata| metadata.tags)
}

/// Reads only the embedded pictures of `path`.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or carries no readable metadata.
pub fn read_artwork(path: &Path) -> Result<Vec<Artwork>, MetadataError> {
    read(path).map(|metadata| metadata.artwork)
}

/// Writes `tags` into the tag block of `path`.
///
/// The write is a patch: a field that carries a value replaces what the file held, a
/// field that carries none keeps it. Items the schema does not model, the embedded
/// artwork and the `REPLAYGAIN_*` items are left untouched. A file without a tag block
/// gets one.
///
/// The patch is applied to the file's primary tag; a file that carries a second tag
/// type (an MP3 with both ID3v2 and APEv2, say) keeps its old values there.
///
/// # Errors
///
/// Returns an error when the file cannot be opened, cannot be parsed, or its tag
/// block cannot be written.
pub fn write_tags(path: &Path, tags: &Tags) -> Result<(), MetadataError> {
    // A file that cannot be opened is an I/O error, not a parse error.
    File::open(path).map_err(|source| MetadataError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    let mut tagged = lofty::probe::Probe::open(path)
        .and_then(lofty::probe::Probe::read)
        .map_err(|err| MetadataError::Parse {
            path: path.to_path_buf(),
            reason: err.to_string(),
        })?;

    let tag_type = tagged.primary_tag_type();
    if tagged.tag(tag_type).is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    if let Some(tag) = tagged.tag_mut(tag_type) {
        apply_patch(tag, tags);
    }

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|source| MetadataError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    tagged
        .save_to(&mut file, lofty::config::WriteOptions::default())
        .map_err(|err| MetadataError::Write {
            path: path.to_path_buf(),
            reason: err.to_string(),
        })?;
    Ok(())
}

/// Applies `tags` to `tag` as a patch: only fields that carry a value change.
fn apply_patch(tag: &mut Tag, tags: &Tags) {
    if let Some(title) = &tags.title {
        set_text(tag, ItemKey::TrackTitle, title);
    }
    if !tags.artists.is_empty() {
        set_texts(tag, ItemKey::TrackArtist, &tags.artists);
    }
    if let Some(album) = &tags.album {
        set_text(tag, ItemKey::AlbumTitle, album);
    }
    if let Some(album_artist) = &tags.album_artist {
        set_text(tag, ItemKey::AlbumArtist, album_artist);
    }
    if !tags.genres.is_empty() {
        set_texts(tag, ItemKey::Genre, &tags.genres);
    }
    if let Some(year) = tags.year {
        let value = year.to_string();
        // Not every format has a year field; the recording date carries it
        // everywhere else.
        if !tag.insert_text(ItemKey::Year, value.clone()) {
            tag.insert_text(ItemKey::RecordingDate, value);
        }
    }
    if let Some(track_number) = tags.track_number {
        set_text(tag, ItemKey::TrackNumber, &track_number.to_string());
    }
    if let Some(track_total) = tags.track_total {
        set_text(tag, ItemKey::TrackTotal, &track_total.to_string());
    }
    if let Some(disc_number) = tags.disc_number {
        set_text(tag, ItemKey::DiscNumber, &disc_number.to_string());
    }
    if let Some(disc_total) = tags.disc_total {
        set_text(tag, ItemKey::DiscTotal, &disc_total.to_string());
    }
    if let Some(comment) = &tags.comment {
        set_text(tag, ItemKey::Comment, comment);
    }
    if let Some(composer) = &tags.composer {
        set_text(tag, ItemKey::Composer, composer);
    }
    if let Some(isrc) = &tags.isrc {
        set_text(tag, ItemKey::Isrc, isrc);
    }
}

/// Replaces the value of `key` with `value`; an empty value clears the key.
fn set_text(tag: &mut Tag, key: ItemKey, value: &str) {
    tag.remove_key(key);
    let value = value.trim();
    if !value.is_empty() {
        tag.insert_text(key, value.to_owned());
    }
}

/// Replaces the values of `key` with `values`; empty values are dropped.
fn set_texts(tag: &mut Tag, key: ItemKey, values: &[String]) {
    tag.remove_key(key);
    for value in values {
        let value = value.trim();
        if !value.is_empty() {
            tag.push(lofty::tag::TagItem::new(
                key,
                ItemValue::Text(value.to_owned()),
            ));
        }
    }
}

/// Item keys the schema models; everything else is preserved in [`Tags::extra`].
const KNOWN_KEYS: [ItemKey; 20] = [
    ItemKey::TrackTitle,
    ItemKey::TrackArtist,
    ItemKey::AlbumTitle,
    ItemKey::AlbumArtist,
    ItemKey::Genre,
    ItemKey::Year,
    ItemKey::RecordingDate,
    ItemKey::TrackNumber,
    ItemKey::TrackTotal,
    ItemKey::DiscNumber,
    ItemKey::DiscTotal,
    ItemKey::Comment,
    ItemKey::Description,
    ItemKey::Composer,
    ItemKey::Isrc,
    ItemKey::AlbumTitleSortOrder,
    ItemKey::ReplayGainTrackGain,
    ItemKey::ReplayGainAlbumGain,
    ItemKey::ReplayGainTrackPeak,
    ItemKey::ReplayGainAlbumPeak,
];

fn extract_tags(tag: &Tag) -> Tags {
    let (track_number, track_total) = number_pair(tag, ItemKey::TrackNumber, ItemKey::TrackTotal);
    let (disc_number, disc_total) = number_pair(tag, ItemKey::DiscNumber, ItemKey::DiscTotal);

    Tags {
        title: single(tag, ItemKey::TrackTitle),
        artists: strings(tag, ItemKey::TrackArtist),
        album: single(tag, ItemKey::AlbumTitle),
        album_artist: single(tag, ItemKey::AlbumArtist),
        genres: strings(tag, ItemKey::Genre),
        year: year(tag),
        track_number,
        track_total,
        disc_number,
        disc_total,
        // Vorbis-comment containers store the comment as `DESCRIPTION`.
        comment: single(tag, ItemKey::Comment).or_else(|| single(tag, ItemKey::Description)),
        composer: single(tag, ItemKey::Composer),
        isrc: single(tag, ItemKey::Isrc),
        extra: extras(tag),
        replay_gain: extract_replay_gain(tag),
    }
}

/// Extracts the `REPLAYGAIN_*` items. Gains parse from the first
/// whitespace-delimited token (`"-12.34 dB"` or `"-12.34"`); peaks parse the
/// same way and are clamped to `0.0..=1.0`. Non-finite or unparseable values
/// leave the field `None`.
fn extract_replay_gain(tag: &Tag) -> ReplayGain {
    ReplayGain {
        track_gain_db: first_number(tag, ItemKey::ReplayGainTrackGain),
        album_gain_db: first_number(tag, ItemKey::ReplayGainAlbumGain),
        track_peak: first_number(tag, ItemKey::ReplayGainTrackPeak)
            .map(|peak| peak.clamp(0.0, 1.0)),
        album_peak: first_number(tag, ItemKey::ReplayGainAlbumPeak)
            .map(|peak| peak.clamp(0.0, 1.0)),
    }
}

/// Parses the first whitespace-delimited token of `key`'s value as a finite
/// `f32`, or `None` when the item is absent or does not parse.
fn first_number(tag: &Tag, key: ItemKey) -> Option<f32> {
    let value = tag.get_string(key)?;
    let token = value.split_whitespace().next()?;
    let parsed: f32 = token.parse().ok()?;
    parsed.is_finite().then_some(parsed)
}

fn extract_artwork(tag: &Tag) -> Vec<Artwork> {
    tag.pictures()
        .iter()
        .map(|picture| Artwork {
            kind: match picture.pic_type() {
                PictureType::CoverFront => ArtworkKind::FrontCover,
                PictureType::CoverBack => ArtworkKind::BackCover,
                _ => ArtworkKind::Other,
            },
            mime: sniff_mime(picture.data()).to_owned(),
            data: picture.data().to_vec(),
        })
        .collect()
}

fn extract_properties(
    properties: &lofty::properties::FileProperties,
    size: u64,
) -> AudioProperties {
    // Durations are bounded by file length, so narrowing milliseconds to u64 is safe.
    #[allow(clippy::cast_possible_truncation)]
    let duration_ms = properties.duration().as_millis() as u64;

    // Some containers declare no bitrate at all: Ogg Vorbis, for example,
    // reports none, and only the average is known. It is the file's size
    // over its length, the way the classic measures it.
    let declared = properties
        .audio_bitrate()
        .or_else(|| properties.overall_bitrate())
        .filter(|bitrate| *bitrate > 0);
    let bitrate = declared.or_else(|| {
        (size > 0 && duration_ms > 0)
            .then(|| u32::try_from(size.saturating_mul(8) / duration_ms).ok())
            .flatten()
            .filter(|kbps| *kbps > 0)
    });

    AudioProperties {
        duration_ms: Some(duration_ms),
        sample_rate: properties.sample_rate(),
        channels: properties.channels().map(u16::from),
        bitrate,
    }
}

/// Trimmed, non-empty values for `key`, in file order.
fn strings(tag: &Tag, key: ItemKey) -> Vec<String> {
    tag.get_strings(key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

fn single(tag: &Tag, key: ItemKey) -> Option<String> {
    strings(tag, key).into_iter().next()
}

/// Reads a number and its total.
///
/// Formats differ: ID3v2 and MP4 expose the total as its own item, while RIFF INFO stores
/// `3/12` in a single field. Both are accepted.
fn number_pair(tag: &Tag, number_key: ItemKey, total_key: ItemKey) -> (Option<u32>, Option<u32>) {
    let Some(raw) = single(tag, number_key) else {
        return (None, None);
    };

    let mut parts = raw.split('/');
    let number = parts.next().and_then(parse_u32);
    let total = parts
        .next()
        .and_then(parse_u32)
        .or_else(|| single(tag, total_key).and_then(|value| parse_u32(&value)));
    (number, total)
}

fn parse_u32(value: &str) -> Option<u32> {
    let digits: String = value
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Extracts a four-digit year from a year or date field.
fn year(tag: &Tag) -> Option<u32> {
    for key in [ItemKey::Year, ItemKey::RecordingDate] {
        let Some(value) = single(tag, key) else {
            continue;
        };
        let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
        if digits.len() >= 4 {
            return digits[..4].parse().ok();
        }
        if let Ok(parsed) = digits.parse::<u32>() {
            return Some(parsed);
        }
    }
    None
}

/// Collects items the schema does not model, keyed by lofty's item-key name.
fn extras(tag: &Tag) -> BTreeMap<String, Vec<String>> {
    let mut extra: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for item in tag.items() {
        let key = item.key();
        if KNOWN_KEYS.contains(&key) {
            continue;
        }

        let name = format!("{key:?}");
        match item.value() {
            ItemValue::Text(text) | ItemValue::Locator(text) => {
                let text = text.trim();
                if !text.is_empty() {
                    extra.entry(name).or_default().push(text.to_owned());
                }
            }
            ItemValue::Binary(data) => {
                extra
                    .entry(name)
                    .or_default()
                    .push(format!("<{} bytes>", data.len()));
            }
        }
    }

    extra
}

/// Infers an image MIME type from its magic bytes.
fn sniff_mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if data.starts_with(b"GIF8") {
        "image/gif"
    } else if data.starts_with(b"BM") {
        "image/bmp"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_container_that_declares_no_bitrate_gets_one_from_its_size() {
        // Ogg Vorbis declares no bitrate, so the average is the file's size
        // over its length.
        for name in ["chirp_44100_stereo.ogg", "tagged_44100_stereo.ogg"] {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/audio")
                .join(name);
            let properties = crate::read_properties(&path).expect("read properties");
            assert!(
                properties.bitrate.is_some_and(|kbps| kbps > 0),
                "{name} should have a bitrate, got {:?}",
                properties.bitrate
            );
        }
    }

    use super::{MetadataError, ReplayGain, Tags, extract_tags, read, read_bytes, sniff_mime};
    use lofty::tag::{ItemKey, Tag, TagType};
    use std::path::{Path, PathBuf};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/audio")
            .join(name)
    }

    fn tag_with(items: &[(ItemKey, &str)]) -> Tag {
        let mut tag = Tag::new(TagType::Id3v2);
        for (key, value) in items {
            tag.insert_text(*key, (*value).to_owned());
        }
        tag
    }

    #[test]
    fn mime_types_are_inferred_from_magic_bytes() {
        assert_eq!(sniff_mime(&[0x89, b'P', b'N', b'G', 0x0D]), "image/png");
        assert_eq!(sniff_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), "image/jpeg");
        assert_eq!(sniff_mime(b"GIF89a"), "image/gif");
        assert_eq!(sniff_mime(b"BM\x00\x00"), "image/bmp");
        assert_eq!(sniff_mime(b"not an image"), "application/octet-stream");
        assert_eq!(sniff_mime(&[]), "application/octet-stream");
    }

    #[test]
    fn replay_gain_reads_track_and_album_values() {
        let tag = tag_with(&[
            (ItemKey::ReplayGainTrackGain, "-12.34 dB"),
            (ItemKey::ReplayGainAlbumGain, "-3.50"),
            (ItemKey::ReplayGainTrackPeak, "0.9"),
            (ItemKey::ReplayGainAlbumPeak, "0.5"),
        ]);

        let gain = extract_tags(&tag).replay_gain;

        assert_eq!(gain.track_gain_db, Some(-12.34));
        assert_eq!(gain.album_gain_db, Some(-3.5));
        assert_eq!(gain.track_peak, Some(0.9));
        assert_eq!(gain.album_peak, Some(0.5));
    }

    #[test]
    fn replay_gain_unparseable_values_stay_none() {
        let tag = tag_with(&[
            (ItemKey::ReplayGainTrackGain, "not-a-number"),
            (ItemKey::ReplayGainAlbumGain, "inf"),
            (ItemKey::ReplayGainTrackPeak, "NaN"),
            (ItemKey::ReplayGainAlbumPeak, "abc dB"),
        ]);

        assert_eq!(extract_tags(&tag).replay_gain, ReplayGain::default());
    }

    #[test]
    fn replay_gain_peaks_clamp_to_unit_range() {
        let tag = tag_with(&[
            (ItemKey::ReplayGainTrackPeak, "1.5"),
            (ItemKey::ReplayGainAlbumPeak, "-0.25"),
        ]);

        let gain = extract_tags(&tag).replay_gain;

        assert_eq!(gain.track_peak, Some(1.0));
        assert_eq!(gain.album_peak, Some(0.0));
    }

    #[test]
    fn replay_gain_absent_keys_yield_default() {
        let tag = Tag::new(TagType::Id3v2);

        assert_eq!(extract_tags(&tag).replay_gain, ReplayGain::default());
    }

    #[test]
    fn empty_tags_report_themselves_as_empty() {
        assert!(Tags::default().is_empty());

        let tags = Tags {
            title: Some("x".to_owned()),
            ..Tags::default()
        };
        assert!(!tags.is_empty());
    }

    #[test]
    fn read_bytes_returns_the_same_tags_as_reading_the_file() {
        let path = fixture("tagged_44100_stereo.wav");
        let bytes = std::fs::read(&path).expect("read fixture");

        let from_bytes = read_bytes(&bytes).expect("read bytes");
        let from_file = read(&path).expect("read file");

        assert_eq!(from_bytes.tags.title, from_file.tags.title);
        assert_eq!(from_bytes.tags.title.as_deref(), Some("Blue Skies"));
        assert_eq!(from_bytes.properties.sample_rate, Some(44_100));
    }

    #[test]
    fn read_bytes_rejects_bytes_that_carry_no_metadata() {
        let err = read_bytes(b"this is not audio, just a line of text").expect_err("must fail");

        assert!(matches!(err, MetadataError::Parse { .. }), "{err}");
    }
}
