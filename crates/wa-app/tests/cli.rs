//! End-to-end tests for the command-line interface.
//!
//! Every test isolates the application from the machine's real configuration by
//! pointing the three directory overrides at a temporary directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn app(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_winamp-rs"));
    command
        .env("WINAMP_RS_CONFIG_DIR", dir.join("config"))
        .env("WINAMP_RS_DATA_DIR", dir.join("data"))
        .env("WINAMP_RS_CACHE_DIR", dir.join("cache"))
        .env_remove("WINAMP_RS_LOG");
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    app(dir).args(args).output().expect("run winamp-rs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

fn fixture_arg(name: &str) -> String {
    fixture(name).to_string_lossy().into_owned()
}

#[test]
fn version_command_prints_the_package_version() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["version"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output).trim(),
        format!("winamp-rs {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn version_flag_prints_the_package_version() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["--version"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn config_path_uses_the_configured_directory() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["config", "path"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output).trim(),
        dir.path()
            .join("config")
            .join("config.toml")
            .display()
            .to_string()
    );
}

#[test]
fn config_show_prints_defaults_when_no_file_exists() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["config", "show"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("[audio]"), "{text}");
    assert!(text.contains("prebuffer_ms = 150"), "{text}");
    assert!(text.contains("volume = 1.0"), "{text}");
}

#[test]
fn config_show_reflects_a_written_configuration() {
    let dir = tempfile::tempdir().expect("temp dir");
    let config_dir = dir.path().join("config");
    fs::create_dir_all(&config_dir).expect("create config dir");
    fs::write(
        config_dir.join("config.toml"),
        "[audio]\nvolume = 0.5\n\n[ui]\nskin = \"bento\"\n",
    )
    .expect("write config");

    let output = run(dir.path(), &["config", "show"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("volume = 0.5"), "{text}");
    assert!(text.contains("skin = \"bento\""), "{text}");
}

#[test]
fn explicit_config_path_is_honoured() {
    let dir = tempfile::tempdir().expect("temp dir");
    let custom = dir.path().join("elsewhere.toml");
    fs::write(&custom, "[ui]\nscale = 3\n").expect("write config");

    let output = run(
        dir.path(),
        &["--config", &custom.to_string_lossy(), "config", "show"],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("scale = 3"));
}

#[test]
fn corrupt_configuration_is_recovered_and_reported() {
    let dir = tempfile::tempdir().expect("temp dir");
    let config_dir = dir.path().join("config");
    fs::create_dir_all(&config_dir).expect("create config dir");
    let config_file = config_dir.join("config.toml");
    fs::write(&config_file, "not = = toml").expect("write config");

    let output = run(dir.path(), &["config", "show"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("not valid TOML"),
        "{}",
        stderr(&output)
    );
    assert!(!config_file.exists(), "corrupt file must be moved aside");
    assert!(config_dir.join("config.toml.bad").exists());
}

#[test]
fn out_of_range_configuration_is_reported_and_reset() {
    let dir = tempfile::tempdir().expect("temp dir");
    let config_dir = dir.path().join("config");
    fs::create_dir_all(&config_dir).expect("create config dir");
    fs::write(
        config_dir.join("config.toml"),
        "[audio]\nbuffer_ms = 999999\n",
    )
    .expect("write config");

    let output = run(dir.path(), &["config", "show"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("buffer_ms"), "{}", stderr(&output));
    assert!(stdout(&output).contains("buffer_ms = 0"));
}

#[test]
fn doctor_reports_paths_and_status() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["doctor"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("config file:"), "{text}");
    assert!(text.contains("defaults (no file yet)"), "{text}");
    assert!(text.contains("data dir:"), "{text}");
    assert!(text.contains("audio output:"), "{text}");
}

#[test]
fn unknown_subcommand_exits_with_the_usage_code() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["frobnicate"]);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn missing_subcommand_exits_with_the_usage_code() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &[]);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn invalid_log_level_fails_with_a_diagnostic() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["--log-level", "wa_audio=bogus", "version"]);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(stderr(&output).contains("log-level"), "{}", stderr(&output));
}

#[test]
fn log_level_flag_is_accepted() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["--log-level", "debug", "doctor"]);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn probe_decodes_a_file_and_reports_it() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(
        dir.path(),
        &["probe", &fixture_arg("chirp_44100_stereo.wav")],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("container: "), "{text}");
    assert!(text.contains("sample rate: 44100 Hz"), "{text}");
    assert!(text.contains("channels: 2"), "{text}");
    assert!(text.contains("frames: 44100"), "{text}");
    assert!(text.contains("decoded frames: 44100"), "{text}");
}

#[test]
fn probe_reports_where_a_seek_landed() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(
        dir.path(),
        &[
            "probe",
            &fixture_arg("chirp_44100_stereo.flac"),
            "--seek",
            "22050",
        ],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("seek to 22050: landed at 22050"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn probe_fails_on_undecodable_input() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(
        dir.path(),
        &["probe", &fixture_arg("malformed/garbage.bin")],
    );

    assert_eq!(output.status.code(), Some(5), "{}", stdout(&output));
    assert!(stderr(&output).contains("error:"), "{}", stderr(&output));
}

#[test]
fn probe_fails_on_a_missing_file() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["probe", "/definitely/not/here.flac"]);

    assert_eq!(output.status.code(), Some(5), "{}", stdout(&output));
}

#[test]
fn devices_command_succeeds_without_devices() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["devices"]);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn play_runs_through_a_null_sink() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(
        dir.path(),
        &[
            "play",
            "--null",
            "--max-seconds",
            "0.4",
            &fixture_arg("chirp_44100_stereo.wav"),
        ],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("playlist: 1 track(s)"), "{text}");
    assert!(text.contains("track started:"), "{text}");
    assert!(text.contains("time limit reached"), "{text}");
}

#[test]
fn play_reports_unreadable_tracks() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(dir.path(), &["play", "--null", "/definitely/not/here.flac"]);

    assert!(!output.status.success(), "{}", stdout(&output));
    assert!(stderr(&output).contains("here.flac"), "{}", stderr(&output));
}

#[test]
fn playlists_round_trip_through_the_command_line() {
    let dir = tempfile::tempdir().expect("temp dir");
    let playlist = dir.path().join("playlist.m3u");

    let created = run(
        dir.path(),
        &[
            "playlist",
            "create",
            &playlist.to_string_lossy(),
            &fixture_arg("chirp_44100_stereo.wav"),
            &fixture_arg("tone_48000_mono.wav"),
        ],
    );
    assert!(created.status.success(), "{}", stderr(&created));
    assert!(
        stdout(&created).contains("wrote 2 track(s)"),
        "{}",
        stdout(&created)
    );

    let shown = run(
        dir.path(),
        &["playlist", "show", &playlist.to_string_lossy()],
    );
    assert!(shown.status.success(), "{}", stderr(&shown));
    let text = stdout(&shown);
    assert!(text.contains("2 track(s)"), "{text}");
    assert!(text.contains("chirp_44100_stereo.wav"), "{text}");
    assert!(text.contains("tone_48000_mono.wav"), "{text}");
}

#[test]
fn playlist_show_rejects_unsupported_formats() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("playlist.cue");
    fs::write(&path, "TITLE \"x\"\n").expect("write");

    let output = run(dir.path(), &["playlist", "show", &path.to_string_lossy()]);

    assert_eq!(output.status.code(), Some(5), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("not a supported playlist format"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn library_scan_indexes_and_reports() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("library.db");

    let output = run(
        dir.path(),
        &[
            "library",
            "scan",
            &fixture("").to_string_lossy(),
            "--db",
            &db.to_string_lossy(),
        ],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("added"), "{text}");
    assert!(text.contains("library: "), "{text}");
    assert!(db.exists(), "the database must be created");
}

#[test]
fn library_search_finds_indexed_tracks() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("library.db");

    let scanned = run(
        dir.path(),
        &[
            "library",
            "scan",
            &fixture("").to_string_lossy(),
            "--db",
            &db.to_string_lossy(),
        ],
    );
    assert!(scanned.status.success(), "{}", stderr(&scanned));

    let output = run(
        dir.path(),
        &["library", "search", "Blue", "--db", &db.to_string_lossy()],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("result(s)"), "{text}");
    assert!(text.contains("Blue Skies"), "{text}");
}

#[test]
fn library_stats_reports_the_schema() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("library.db");

    let output = run(
        dir.path(),
        &["library", "stats", "--db", &db.to_string_lossy()],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("schema version: 2"), "{text}");
    assert!(text.contains("tracks: 0"), "{text}");
}

#[test]
fn winamp_ini_import_maps_and_preserves_settings() {
    let dir = tempfile::tempdir().expect("temp dir");
    let ini = dir.path().join("winamp.ini");
    fs::write(
        &ini,
        "[Winamp]\nvolume=128\npan=-64\nshuffle=1\n\n[Other]\nkey=value\n",
    )
    .expect("write ini");

    let preview = run(
        dir.path(),
        &["config", "import-winamp", &ini.to_string_lossy()],
    );
    assert!(preview.status.success(), "{}", stderr(&preview));
    let text = stdout(&preview);
    assert!(text.contains("Winamp.volume"), "{text}");
    assert!(text.contains("Winamp.pan"), "{text}");
    assert!(text.contains("preserved 2 key(s)"), "{text}");
    assert!(text.contains("nothing was written"), "{text}");

    let written = run(
        dir.path(),
        &["config", "import-winamp", &ini.to_string_lossy(), "--write"],
    );
    assert!(written.status.success(), "{}", stderr(&written));

    let shown = run(dir.path(), &["config", "show"]);
    let config = stdout(&shown);
    assert!(config.contains("volume = 0.5019608"), "{config}");
    assert!(config.contains("[legacy.Winamp]"), "{config}");
    assert!(config.contains("shuffle = \"1\""), "{config}");
    assert!(config.contains("[legacy.Other]"), "{config}");
}

#[test]
fn winamp_ini_import_reports_missing_files() {
    let dir = tempfile::tempdir().expect("temp dir");

    let output = run(
        dir.path(),
        &["config", "import-winamp", "/definitely/not/here.ini"],
    );

    assert!(!output.status.success(), "{}", stdout(&output));
    assert!(stderr(&output).contains("error:"), "{}", stderr(&output));
}

#[test]
fn ui_snapshot_writes_a_png_of_the_four_windows() {
    let dir = tempfile::tempdir().expect("temp dir");
    let snapshot = dir.path().join("snapshot.png");

    let output = run(
        dir.path(),
        &[
            "ui",
            "--snapshot",
            &snapshot.to_string_lossy(),
            &fixture_arg("chirp_44100_stereo.wav"),
        ],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let bytes = fs::read(&snapshot).expect("snapshot was written");
    assert!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "the snapshot is not a PNG"
    );
    // IHDR width and height are big-endian at offsets 16 and 20.
    let width = u32::from_be_bytes(bytes[16..20].try_into().expect("width bytes"));
    let height = u32::from_be_bytes(bytes[20..24].try_into().expect("height bytes"));
    assert_eq!((width, height), (275, 580));
}

#[test]
fn ui_snapshot_with_a_missing_fixture_exits_with_the_input_code() {
    let dir = tempfile::tempdir().expect("temp dir");
    let snapshot = dir.path().join("snapshot.png");

    let output = run(
        dir.path(),
        &[
            "ui",
            "--snapshot",
            &snapshot.to_string_lossy(),
            "/definitely/not/here.wav",
        ],
    );

    assert_eq!(output.status.code(), Some(5), "{}", stderr(&output));
    assert!(!snapshot.exists(), "no snapshot should be written");
}

#[test]
fn ui_snapshot_with_a_skin_renders_differently_from_the_builtin_skin() {
    let dir = tempfile::tempdir().expect("temp dir");
    let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/skins/default.wsz");
    let plain = dir.path().join("plain.png");
    let skinned = dir.path().join("skinned.png");

    let output = run(
        dir.path(),
        &[
            "ui",
            "--snapshot",
            &plain.to_string_lossy(),
            &fixture_arg("chirp_44100_stereo.wav"),
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let output = run(
        dir.path(),
        &[
            "ui",
            "--snapshot",
            &skinned.to_string_lossy(),
            "--skin",
            &skin.to_string_lossy(),
            &fixture_arg("chirp_44100_stereo.wav"),
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let plain_bytes = fs::read(&plain).expect("plain snapshot was written");
    let skinned_bytes = fs::read(&skinned).expect("skinned snapshot was written");
    assert!(skinned_bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    assert_ne!(
        plain_bytes, skinned_bytes,
        "the skin did not change the rendered snapshot"
    );
}

#[test]
fn tag_get_prints_the_tags_of_a_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let output = run(
        dir.path(),
        &["tag", "get", &fixture_arg("tagged_44100_stereo.flac")],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("title: Blue Skies"), "{text}");
    assert!(text.contains("artist: Test Artist"), "{text}");
}

#[test]
fn tag_set_writes_the_supplied_fields() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("copy.flac");
    fs::copy(fixture("chirp_44100_stereo.flac"), &target).expect("copy the fixture");

    let output = run(
        dir.path(),
        &[
            "tag",
            "set",
            &target.to_string_lossy(),
            "--title",
            "Written Title",
            "--artist",
            "Written Artist",
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let output = run(dir.path(), &["tag", "get", &target.to_string_lossy()]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("title: Written Title"), "{text}");
    assert!(text.contains("artist: Written Artist"), "{text}");
}
