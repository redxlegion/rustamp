//! Safe mode must keep the code of a plugin it does not allow from running.
//!
//! The gate is the file name: it is the only name the host knows before it
//! opens the library, so a plugin that is not listed is skipped without the
//! dynamic loader ever touching it.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::fs;
use std::path::Path;
use wa_config::PluginsConfig;
use wa_plugin_host::PluginHost;

/// A configuration with safe mode on or off.
fn config(safe_mode: bool, allowlist: &[&str]) -> PluginsConfig {
    PluginsConfig {
        safe_mode,
        allowlist: allowlist.iter().map(|name| (*name).to_owned()).collect(),
        ..PluginsConfig::default()
    }
}

/// Writes a file that is not a loadable library into the input directory.
fn write_unloadable_plugin(root: &Path, name: &str) -> std::path::PathBuf {
    let directory = root.join("input");
    fs::create_dir_all(&directory).expect("create the input directory");
    let path = directory.join(name);
    fs::write(&path, b"not a shared library").expect("write the plugin");
    path
}

#[test]
fn a_plugin_that_is_not_allowed_is_skipped_without_being_loaded() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_unloadable_plugin(dir.path(), "in_evil.so");

    // Safe mode is on and the allowlist is empty: the plugin must not be
    // loaded, so the host must not even try to open the library.
    let host = PluginHost::load_all(dir.path(), &config(true, &[]));

    assert!(
        host.plugins().is_empty(),
        "a plugin that is not allowed was loaded"
    );
    assert!(
        host.errors().is_empty(),
        "the plugin was opened instead of skipped: {:?}",
        host.errors()
    );
    assert_eq!(host.skipped().len(), 1, "the skip was not reported");
    assert_eq!(host.skipped()[0].file_stem, "in_evil");
    assert_eq!(host.skipped()[0].path, path);
    assert!(
        host.skipped()[0].reason.contains("safe mode"),
        "unexpected reason: {}",
        host.skipped()[0].reason
    );
}

#[test]
fn an_allowed_plugin_is_opened() {
    let dir = tempfile::tempdir().expect("temp dir");
    write_unloadable_plugin(dir.path(), "in_allowed.so");

    // The plugin is on the allowlist, so the host opens it. The file is not a
    // library, so the host reports the failure — that is what tells the two
    // paths apart.
    let host = PluginHost::load_all(dir.path(), &config(true, &["in_allowed"]));

    assert!(host.skipped().is_empty(), "the plugin was skipped");
    assert_eq!(
        host.errors().len(),
        1,
        "the allowed plugin was not opened: {:?}",
        host.errors()
    );
}

#[test]
fn a_plugin_is_loaded_when_safe_mode_is_off() {
    let dir = tempfile::tempdir().expect("temp dir");
    write_unloadable_plugin(dir.path(), "in_anything.so");

    // Safe mode is off: every discovered plugin is opened, and the failure
    // of the unloadable file is reported as a failure.
    let host = PluginHost::load_all(dir.path(), &config(false, &[]));

    assert!(host.skipped().is_empty(), "the plugin was skipped");
    assert_eq!(host.errors().len(), 1, "the plugin was not opened");
}
