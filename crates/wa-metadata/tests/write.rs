//! Tag writing against copies of the committed fixtures.
//!
//! The fixtures are copied into a temporary directory first: writing must never touch the
//! committed files.

use std::fs;
use std::path::{Path, PathBuf};
use wa_metadata::{MetadataError, Tags, read_artwork, read_tags, write_tags};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// Copies a fixture into `directory` and returns the copy's path.
fn copy_into(directory: &Path, name: &str) -> PathBuf {
    let target = directory.join(name);
    fs::copy(fixture(name), &target).expect("copy the fixture");
    target
}

/// Writes a WAV file without any tag block and returns its path.
fn untagged_wav(directory: &Path) -> PathBuf {
    let frames = 1_000_u32;
    let data_len = frames * 4;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&44_100_u32.to_le_bytes());
    bytes.extend_from_slice(&176_400_u32.to_le_bytes());
    bytes.extend_from_slice(&4_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.resize(bytes.len() + data_len as usize, 0);

    let path = directory.join("untagged.wav");
    fs::write(&path, bytes).expect("write the WAV");
    path
}

#[test]
fn writing_a_title_keeps_the_other_tags() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = copy_into(directory.path(), "tagged_44100_stereo.flac");

    let before = read_tags(&path).expect("read");
    assert!(before.title.is_some(), "the fixture carries a title");

    let written = Tags {
        title: Some("Patched Title".to_owned()),
        ..Tags::default()
    };
    write_tags(&path, &written).expect("write");

    let after = read_tags(&path).expect("read");
    assert_eq!(after.title.as_deref(), Some("Patched Title"));
    assert_eq!(after.artists, before.artists, "the artists must not change");
    assert_eq!(after.album, before.album, "the album must not change");
    assert_eq!(after.album_artist, before.album_artist);
    assert_eq!(after.genres, before.genres);
    assert_eq!(after.year, before.year);
    assert_eq!(after.track_number, before.track_number);
    assert_eq!(after.track_total, before.track_total);
    assert_eq!(after.disc_number, before.disc_number);
    assert_eq!(after.disc_total, before.disc_total);
    assert_eq!(after.comment, before.comment);
    assert_eq!(after.composer, before.composer);
    assert_eq!(after.isrc, before.isrc);
    assert_eq!(
        after.extra, before.extra,
        "unmodelled items must not change"
    );
    assert_eq!(after.replay_gain, before.replay_gain);
}

#[test]
fn writing_keeps_the_replay_gain_items() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = copy_into(directory.path(), "tagged_44100_stereo.flac");

    // Write the replay-gain items with lofty: the metadata layer never
    // writes them, so they are the interesting case.
    write_replay_gain(&path);

    let before = read_tags(&path).expect("read");
    assert_eq!(before.replay_gain.track_gain_db, Some(-3.5));
    assert_eq!(before.replay_gain.track_peak, Some(0.9));

    let written = Tags {
        title: Some("Patched Title".to_owned()),
        ..Tags::default()
    };
    write_tags(&path, &written).expect("write");

    let after = read_tags(&path).expect("read");
    assert_eq!(
        after.replay_gain, before.replay_gain,
        "the replay gain changed"
    );
    assert_eq!(after.replay_gain.track_gain_db, Some(-3.5));
    assert_eq!(after.replay_gain.track_peak, Some(0.9));
}

/// Writes `REPLAYGAIN_*` items into `path` with lofty.
fn write_replay_gain(path: &Path) {
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::{ItemKey, Tag};

    let mut tagged = lofty::probe::Probe::open(path)
        .and_then(lofty::probe::Probe::read)
        .expect("read the fixture");
    let tag_type = tagged.primary_tag_type();
    if tagged.tag(tag_type).is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged.tag_mut(tag_type).expect("the tag was inserted");
    tag.insert_text(ItemKey::ReplayGainTrackGain, "-3.5 dB".to_owned());
    tag.insert_text(ItemKey::ReplayGainTrackPeak, "0.9".to_owned());

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .expect("open the fixture");
    tagged
        .save_to(&mut file, lofty::config::WriteOptions::default())
        .expect("write the fixture");
}

#[test]
fn writing_keeps_the_artwork() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = copy_into(directory.path(), "tagged_cover_44100_stereo.mp3");

    let before = read_artwork(&path).expect("read");
    assert!(!before.is_empty(), "the fixture carries artwork");

    let written = Tags {
        title: Some("Patched Title".to_owned()),
        comment: Some("patched comment".to_owned()),
        ..Tags::default()
    };
    write_tags(&path, &written).expect("write");

    let after = read_artwork(&path).expect("read");
    assert_eq!(after, before, "the artwork changed");
    let tags = read_tags(&path).expect("read");
    assert_eq!(tags.title.as_deref(), Some("Patched Title"));
    assert_eq!(tags.comment.as_deref(), Some("patched comment"));
}

#[test]
fn writing_creates_a_tag_block() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = untagged_wav(directory.path());

    assert!(
        read_tags(&path).expect("read").is_empty(),
        "the file carries no tags"
    );

    let written = Tags {
        title: Some("New Title".to_owned()),
        artists: vec!["First Artist".to_owned(), "Second Artist".to_owned()],
        album: Some("New Album".to_owned()),
        year: Some(2026),
        ..Tags::default()
    };
    write_tags(&path, &written).expect("write");

    let tags = read_tags(&path).expect("read");
    assert_eq!(tags.title.as_deref(), Some("New Title"));
    assert_eq!(tags.artists, vec!["First Artist", "Second Artist"]);
    assert_eq!(tags.album.as_deref(), Some("New Album"));
    assert_eq!(tags.year, Some(2026));
}

#[test]
fn writing_every_field_lands_in_a_vorbis_comment() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = copy_into(directory.path(), "chirp_44100_stereo.flac");

    let written = Tags {
        title: Some("New Title".to_owned()),
        artists: vec!["First Artist".to_owned(), "Second Artist".to_owned()],
        album: Some("New Album".to_owned()),
        album_artist: Some("New Album Artist".to_owned()),
        genres: vec!["Jazz".to_owned(), "Blues".to_owned()],
        year: Some(2026),
        track_number: Some(3),
        track_total: Some(12),
        disc_number: Some(1),
        disc_total: Some(2),
        comment: Some("new comment".to_owned()),
        composer: Some("New Composer".to_owned()),
        isrc: Some("USABC1234567".to_owned()),
        ..Tags::default()
    };
    write_tags(&path, &written).expect("write");

    let tags = read_tags(&path).expect("read");
    assert_eq!(tags.title.as_deref(), Some("New Title"));
    assert_eq!(tags.artists, vec!["First Artist", "Second Artist"]);
    assert_eq!(tags.album.as_deref(), Some("New Album"));
    assert_eq!(tags.album_artist.as_deref(), Some("New Album Artist"));
    assert_eq!(tags.genres, vec!["Jazz", "Blues"]);
    assert_eq!(tags.year, Some(2026));
    assert_eq!(tags.track_number, Some(3));
    assert_eq!(tags.track_total, Some(12));
    assert_eq!(tags.disc_number, Some(1));
    assert_eq!(tags.disc_total, Some(2));
    assert_eq!(tags.comment.as_deref(), Some("new comment"));
    assert_eq!(tags.composer.as_deref(), Some("New Composer"));
    assert_eq!(tags.isrc.as_deref(), Some("USABC1234567"));
}

#[test]
fn writing_to_read_only_media_fails_and_leaves_the_file_unchanged() {
    if running_as_root() {
        // Root may write to a file with mode `0444`, so the write would
        // succeed and the test would prove nothing.
        return;
    }
    let directory = tempfile::tempdir().expect("temp dir");
    let path = untagged_wav(directory.path());
    let before = fs::read(&path).expect("read the file");

    // The permission bits are what make the write fail: the file itself is
    // read-only for the owner as well.
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).expect("make the file read-only");

    let written = Tags {
        title: Some("Patched Title".to_owned()),
        ..Tags::default()
    };
    let error = write_tags(&path, &written).expect_err("a read-only file must fail");
    assert!(
        matches!(error, MetadataError::Io { .. }),
        "the failure must be an I/O error, got {error}"
    );

    assert_eq!(
        fs::read(&path).expect("read the file"),
        before,
        "the read-only file was changed"
    );

    // The file must be writable again, so the temporary directory can be
    // cleaned up on every platform.
    restore_write_access(&path);
}

/// Whether the test runs with the privileges of root.
#[cfg(unix)]
fn running_as_root() -> bool {
    use std::os::unix::fs::MetadataExt;

    // A file the test creates belongs to the effective user of the process.
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("owner");
    fs::write(&path, b"x").expect("write the file");
    fs::metadata(&path).expect("metadata").uid() == 0
}

/// Whether the test runs with the privileges of root.
#[cfg(not(unix))]
fn running_as_root() -> bool {
    false
}

/// Makes `path` writable again.
#[cfg(unix)]
fn restore_write_access(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).expect("make the file writable");
}

/// Makes `path` writable again.
///
/// On Windows there is no `PermissionsExt`, so clearing the read-only
/// attribute is the only way to make the file writable again.
#[cfg(not(unix))]
#[allow(clippy::permissions_set_readonly_false)]
fn restore_write_access(path: &Path) {
    let mut permissions = fs::metadata(path).expect("metadata").permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).expect("make the file writable");
}

#[test]
fn writing_to_a_missing_file_fails() {
    let written = Tags {
        title: Some("Nothing".to_owned()),
        ..Tags::default()
    };
    let error = write_tags(Path::new("/nonexistent/winamp-rs/missing.flac"), &written)
        .expect_err("a missing file must fail");
    assert!(matches!(
        error,
        MetadataError::Parse { .. } | MetadataError::Io { .. }
    ));
}
