//! Media library behaviour against the committed fixtures.

use std::fs;
use std::path::{Path, PathBuf};
use wa_library::{IndexReport, Library, LibraryError, SCHEMA_VERSION};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// Copies fixtures into a temporary directory so indexing can mutate them.
fn workspace(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    for name in files {
        let target = dir.path().join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::copy(fixture(name), target).expect("copy fixture");
    }
    dir
}

fn library() -> Library {
    Library::open_in_memory().expect("open library")
}

#[test]
fn opening_creates_the_current_schema() {
    let library = library();

    assert_eq!(library.schema_version().expect("version"), SCHEMA_VERSION);
    assert_eq!(library.track_count().expect("count"), 0);
    assert_eq!(library.folders().expect("folders").len(), 0);
}

#[test]
fn an_older_schema_is_migrated_without_losing_data() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("library.db");

    {
        let conn = rusqlite::Connection::open(&path).expect("open");
        conn.execute_batch(wa_library::MIGRATION_1)
            .expect("apply v1");
        conn.execute_batch("PRAGMA user_version = 1;")
            .expect("set version");
        conn.execute(
            "INSERT INTO files (path, size, mtime, indexed_at) VALUES ('/old.flac', 10, 20, 30)",
            [],
        )
        .expect("insert file");
        let file_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO tracks (file_id, title, artist) VALUES (?1, 'Old Song', 'Old Artist')",
            [file_id],
        )
        .expect("insert track");
    }

    let library = Library::open(&path).expect("open");

    assert_eq!(library.schema_version().expect("version"), SCHEMA_VERSION);
    let results = library.search("Old", 10).expect("search");
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].title.as_deref(), Some("Old Song"));
}

#[test]
fn a_newer_schema_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("library.db");
    {
        let conn = rusqlite::Connection::open(&path).expect("open");
        conn.execute_batch("PRAGMA user_version = 99;")
            .expect("set version");
    }

    let err = Library::open(&path).expect_err("a newer schema must be refused");

    assert!(
        matches!(
            err,
            LibraryError::UnsupportedSchema {
                found: 99,
                supported: SCHEMA_VERSION
            }
        ),
        "{err}"
    );
}

#[test]
fn indexing_is_incremental_and_idempotent() {
    let dir = workspace(&[
        "tagged_44100_stereo.mp3",
        "tagged_44100_stereo.flac",
        "chirp_44100_stereo.wav",
    ]);
    let mut library = library();

    let first = library.index_folder(dir.path()).expect("index");
    assert_eq!(
        first,
        IndexReport {
            scanned: 3,
            added: 3,
            ..IndexReport::default()
        },
        "{first:?}"
    );
    assert_eq!(library.track_count().expect("count"), 3);

    let second = library.index_folder(dir.path()).expect("reindex");
    assert_eq!(second.added, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.unchanged, 3);
    assert_eq!(second.removed, 0);

    // Replace one file with unreadable content: it is re-read and reported as failed.
    fs::write(
        dir.path().join("chirp_44100_stereo.wav"),
        b"not audio at all",
    )
    .expect("write");
    let third = library.index_folder(dir.path()).expect("reindex");
    assert_eq!(third.updated, 1);
    assert_eq!(third.unchanged, 2);
    assert_eq!(third.failed, 1);
    assert_eq!(library.track_count().expect("count"), 2);

    // Remove a file: its rows disappear.
    fs::remove_file(dir.path().join("tagged_44100_stereo.flac")).expect("remove");
    let fourth = library.index_folder(dir.path()).expect("reindex");
    assert_eq!(fourth.removed, 1);
    assert_eq!(library.track_count().expect("count"), 1);
}

#[test]
fn search_matches_fields_and_prefixes() {
    let dir = workspace(&["tagged_44100_stereo.mp3", "tagged_44100_stereo.flac"]);
    let mut library = library();
    library.index_folder(dir.path()).expect("index");

    assert_eq!(library.track_count().expect("count"), 2);
    assert_eq!(library.search("   ", 10).expect("search").len(), 0);
    assert_eq!(
        library
            .search("nothing matches this", 10)
            .expect("search")
            .len(),
        0
    );

    for query in ["Jazz", "Test", "Test Album"] {
        let results = library.search(query, 10).expect("search");
        assert_eq!(results.len(), 2, "query {query:?}: {results:?}");
    }

    if library.has_full_text_search() {
        // Full-text search matches whole terms and prefixes, across fields.
        for query in ["Blue Skies", "Blu", "Test Artist", "Various Artists"] {
            let results = library.search(query, 10).expect("search");
            assert_eq!(results.len(), 2, "query {query:?}: {results:?}");
        }
    } else {
        // The fallback matches substrings within a single field.
        let results = library.search("Blue", 10).expect("search");
        assert_eq!(results.len(), 2, "{results:?}");
    }

    let limited = library.search("Test", 1).expect("search");
    assert_eq!(limited.len(), 1, "the limit must be honoured");
}

#[test]
fn indexed_tracks_expose_tags_and_properties() {
    let dir = workspace(&["tagged_44100_stereo.flac", "chirp_44100_stereo.wav"]);
    let mut library = library();
    library.index_folder(dir.path()).expect("index");

    let tracks = library.tracks(10, 0).expect("tracks");
    assert_eq!(tracks.len(), 2);

    let tagged = tracks
        .iter()
        .find(|track| track.title.as_deref() == Some("Blue Skies"))
        .expect("tagged track");
    assert_eq!(tagged.artist.as_deref(), Some("Test Artist"));
    assert_eq!(tagged.album.as_deref(), Some("Test Album"));
    assert_eq!(tagged.genre.as_deref(), Some("Jazz"));
    assert_eq!(tagged.year, Some(2007));
    assert_eq!(tagged.track_number, Some(3));
    assert_eq!(tagged.sample_rate, Some(44_100));
    assert_eq!(tagged.channels, Some(2));
    assert_eq!(tagged.container.as_deref(), Some("Flac"));
    assert!(tagged.duration_ms.is_some());

    let untagged = tracks
        .iter()
        .find(|track| track.title.is_none())
        .expect("untagged track");
    assert_eq!(untagged.sample_rate, Some(44_100));
    assert!(untagged.artist.is_none());
}

#[test]
fn artwork_is_stored_once_per_image() {
    let dir = tempfile::tempdir().expect("temp dir");
    fs::copy(
        fixture("tagged_cover_44100_stereo.mp3"),
        dir.path().join("a.mp3"),
    )
    .expect("copy");
    fs::copy(
        fixture("tagged_cover_44100_stereo.mp3"),
        dir.path().join("b.mp3"),
    )
    .expect("copy");

    let mut library = library();
    library.index_folder(dir.path()).expect("index");

    assert_eq!(library.track_count().expect("count"), 2);
    assert_eq!(
        library.artwork_count().expect("artwork"),
        1,
        "identical pictures must be stored once"
    );

    let tracks = library.tracks(10, 0).expect("tracks");
    let artwork = library.artwork(tracks[0].id).expect("artwork");
    assert_eq!(artwork.len(), 1);
    assert_eq!(artwork[0].mime, "image/png");
    assert_ne!(artwork[0].data.len(), 0, "the picture must carry bytes");
}

#[test]
fn unreadable_files_are_reported_as_failed() {
    let dir = tempfile::tempdir().expect("temp dir");
    fs::write(dir.path().join("broken.flac"), b"not audio").expect("write");

    let mut library = library();
    let report = library.index_folder(dir.path()).expect("index");

    assert_eq!(report.scanned, 1);
    assert_eq!(report.added, 1, "the file itself is recorded");
    assert_eq!(report.failed, 1, "its metadata could not be read");
    assert_eq!(library.track_count().expect("count"), 0);
}

#[test]
fn folders_are_recorded_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let library = library();

    library.add_folder(dir.path()).expect("add");
    library.add_folder(dir.path()).expect("add again");

    assert_eq!(library.folders().expect("folders"), vec![dir.path()]);
}

#[test]
fn indexing_a_missing_folder_is_an_error() {
    let mut library = library();

    let err = library
        .index_folder(Path::new("/definitely/not/here"))
        .expect_err("must fail");

    assert!(matches!(err, LibraryError::Io { .. }), "{err}");
}
