//! Round-trip guarantees for every writable playlist format.

use std::fs;
use std::path::{Path, PathBuf};
use wa_playlist::{Playlist, load, save};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// A music folder with one nested file, so relative paths are exercised.
fn music_folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    fs::create_dir(dir.path().join("sub")).expect("create sub");
    fs::copy(
        fixture("chirp_44100_stereo.flac"),
        dir.path().join("sub/a.flac"),
    )
    .expect("copy");
    fs::copy(fixture("tone_48000_mono.wav"), dir.path().join("b.wav")).expect("copy");
    dir
}

fn entries(playlist: &Playlist) -> Vec<(PathBuf, Option<String>, Option<u64>)> {
    playlist
        .iter()
        .map(|entry| (entry.path.clone(), entry.title.clone(), entry.length_ms))
        .collect()
}

#[test]
fn every_writable_format_round_trips_entries() {
    let dir = music_folder();

    let mut playlist = Playlist::new();
    playlist.push_entry(
        dir.path().join("sub/a.flac"),
        Some("Ünïcode — 日本語".to_owned()),
        Some(1_000),
    );
    playlist.push_entry(
        dir.path().join("b.wav"),
        Some("Second & <odd>".to_owned()),
        Some(2_000),
    );

    for extension in ["m3u", "m3u8", "pls", "xspf"] {
        let path = dir.path().join(format!("playlist.{extension}"));
        save(&path, &playlist).unwrap_or_else(|err| panic!("{extension}: save: {err}"));
        let loaded = load(&path).unwrap_or_else(|err| panic!("{extension}: load: {err}"));

        assert_eq!(
            entries(&loaded),
            entries(&playlist),
            "{extension}: entries changed"
        );
    }
}

#[test]
fn relative_entries_resolve_to_the_same_files() {
    let dir = music_folder();

    let mut playlist = Playlist::new();
    playlist.push_entry("sub/a.flac", None, None);
    playlist.push_entry("b.wav", None, None);

    let path = dir.path().join("playlist.m3u");
    save(&path, &playlist).expect("save");
    let loaded = load(&path).expect("load");

    assert_eq!(
        entries(&loaded),
        vec![
            (dir.path().join("sub/a.flac"), None, None),
            (dir.path().join("b.wav"), None, None),
        ]
    );
}

#[test]
fn written_playlists_do_not_embed_absolute_paths() {
    let dir = music_folder();

    let mut playlist = Playlist::new();
    playlist.push_entry(dir.path().join("sub/a.flac"), Some("A".to_owned()), None);

    for extension in ["m3u", "m3u8", "pls", "xspf"] {
        let path = dir.path().join(format!("playlist.{extension}"));
        save(&path, &playlist).expect("save");

        let text = fs::read_to_string(&path).expect("read");
        assert!(
            !text.contains(dir.path().to_string_lossy().as_ref()),
            "{extension} embeds an absolute path: {text}"
        );
    }
}

#[test]
fn entries_outside_the_playlist_folder_keep_their_absolute_path() {
    let dir = music_folder();
    let outside = tempfile::tempdir().expect("temp dir");
    let external = outside.path().join("elsewhere.flac");
    fs::copy(fixture("chirp_44100_stereo.flac"), &external).expect("copy");

    let mut playlist = Playlist::new();
    playlist.push_entry(&external, None, None);

    let path = dir.path().join("playlist.m3u");
    save(&path, &playlist).expect("save");
    let loaded = load(&path).expect("load");

    assert_eq!(loaded.get(0).expect("entry").path, external);
}

#[test]
fn an_empty_playlist_round_trips() {
    let dir = music_folder();
    let playlist = Playlist::new();

    for extension in ["m3u", "m3u8", "pls", "xspf"] {
        let path = dir.path().join(format!("playlist.{extension}"));
        save(&path, &playlist).expect("save");
        let loaded = load(&path).expect("load");

        assert!(loaded.is_empty(), "{extension} should stay empty");
    }
}
