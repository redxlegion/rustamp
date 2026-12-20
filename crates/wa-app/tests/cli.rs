//! End-to-end tests for the command-line interface.
//!
//! Every test isolates the application from the machine's real configuration by
//! pointing the three directory overrides at a temporary directory.

use std::fs;
use std::path::Path;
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
    assert!(text.contains("audio output: not implemented"), "{text}");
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
