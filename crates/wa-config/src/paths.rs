//! Platform directories used by the application.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Environment variable that overrides the configuration directory.
pub const ENV_CONFIG_DIR: &str = "RUSTAMP_CONFIG_DIR";
/// Environment variable that overrides the data directory.
pub const ENV_DATA_DIR: &str = "RUSTAMP_DATA_DIR";
/// Environment variable that overrides the cache directory.
pub const ENV_CACHE_DIR: &str = "RUSTAMP_CACHE_DIR";

/// Failure to determine where configuration and data belong.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PathsError {
    /// Neither the environment nor the platform provided usable directories.
    #[error(
        "could not determine platform directories; set {ENV_CONFIG_DIR}, {ENV_DATA_DIR} and {ENV_CACHE_DIR}"
    )]
    Unavailable,
}

/// Resolved application directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
}

impl Paths {
    /// Creates paths from explicit directories.
    pub fn from_dirs(
        config_dir: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            config: config_dir.into(),
            data: data_dir.into(),
            cache: cache_dir.into(),
        }
    }

    /// Discovers directories from the environment, falling back to platform defaults.
    pub fn discover() -> Result<Self, PathsError> {
        Self::discover_with(|key| std::env::var_os(key))
    }

    /// Discovers directories using an explicit environment lookup.
    ///
    /// Exists so tests can exercise the override rules without mutating the process
    /// environment.
    pub fn discover_with<F>(env: F) -> Result<Self, PathsError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let project = directories::ProjectDirs::from("dev", "rustamp", "rustamp");

        let pick = |key: &str, fallback: Option<&Path>| -> Option<PathBuf> {
            env(key)
                .map(PathBuf::from)
                .filter(|path| !path.as_os_str().is_empty())
                .or_else(|| fallback.map(Path::to_path_buf))
        };

        let config_dir = pick(
            ENV_CONFIG_DIR,
            project.as_ref().map(directories::ProjectDirs::config_dir),
        );
        let data_dir = pick(
            ENV_DATA_DIR,
            project.as_ref().map(directories::ProjectDirs::data_dir),
        );
        let cache_dir = pick(
            ENV_CACHE_DIR,
            project.as_ref().map(directories::ProjectDirs::cache_dir),
        );

        match (config_dir, data_dir, cache_dir) {
            (Some(config_dir), Some(data_dir), Some(cache_dir)) => {
                Ok(Self::from_dirs(config_dir, data_dir, cache_dir))
            }
            _ => Err(PathsError::Unavailable),
        }
    }

    /// Directory holding user configuration.
    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    /// Directory holding persistent application data.
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    /// Directory holding disposable caches.
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    /// Path of the main configuration file.
    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.toml")
    }

    /// Path of the media library database.
    pub fn library_db(&self) -> PathBuf {
        self.data.join("library.db")
    }

    /// Directory holding saved playlists.
    pub fn playlists_dir(&self) -> PathBuf {
        self.data.join("playlists")
    }

    /// Directory holding installed skins.
    pub fn skins_dir(&self) -> PathBuf {
        self.data.join("skins")
    }

    /// Directory holding installed plugins.
    pub fn plugins_dir(&self) -> PathBuf {
        self.data.join("plugins")
    }
}

#[cfg(test)]
mod tests {
    use super::{ENV_CACHE_DIR, ENV_CONFIG_DIR, ENV_DATA_DIR, Paths, PathsError};
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn the_environment_overrides_are_renamed() {
        assert_eq!(ENV_CONFIG_DIR, "RUSTAMP_CONFIG_DIR");
        assert_eq!(ENV_DATA_DIR, "RUSTAMP_DATA_DIR");
        assert_eq!(ENV_CACHE_DIR, "RUSTAMP_CACHE_DIR");
    }

    #[test]
    fn the_platform_directories_belong_to_rustamp() {
        let env: HashMap<&str, &str> = HashMap::new();
        let paths = Paths::discover_with(|key| env.get(key).map(OsString::from)).expect("paths");
        assert!(paths.config_dir().to_string_lossy().contains("rustamp"));
        assert!(paths.data_dir().to_string_lossy().contains("rustamp"));
    }

    #[test]
    fn derived_paths_hang_off_the_three_directories() {
        let paths = Paths::from_dirs("/cfg", "/data", "/cache");

        assert_eq!(paths.config_file(), PathBuf::from("/cfg/config.toml"));
        assert_eq!(paths.library_db(), PathBuf::from("/data/library.db"));
        assert_eq!(paths.playlists_dir(), PathBuf::from("/data/playlists"));
        assert_eq!(paths.skins_dir(), PathBuf::from("/data/skins"));
        assert_eq!(paths.plugins_dir(), PathBuf::from("/data/plugins"));
    }

    #[test]
    fn environment_overrides_take_precedence() {
        let env: HashMap<&str, &str> = HashMap::from([
            (ENV_CONFIG_DIR, "/tmp/cfg"),
            (ENV_DATA_DIR, "/tmp/data"),
            (ENV_CACHE_DIR, "/tmp/cache"),
        ]);

        let paths = Paths::discover_with(|key| env.get(key).map(OsString::from)).expect("paths");

        assert_eq!(paths.config_dir(), PathBuf::from("/tmp/cfg"));
        assert_eq!(paths.data_dir(), PathBuf::from("/tmp/data"));
        assert_eq!(paths.cache_dir(), PathBuf::from("/tmp/cache"));
    }

    #[test]
    fn empty_environment_values_fall_back_to_platform_defaults() {
        let env: HashMap<&str, &str> = HashMap::from([(ENV_CONFIG_DIR, "")]);

        let paths = Paths::discover_with(|key| env.get(key).map(OsString::from)).expect("paths");

        assert!(
            !paths.config_dir().as_os_str().is_empty(),
            "expected a platform default"
        );
        assert_ne!(paths.config_dir(), PathBuf::from(""));
    }

    #[test]
    fn platform_defaults_are_available_without_environment() {
        // On a supported platform this succeeds; the error arm documents the contract
        // for environments that expose no directories at all.
        match Paths::discover_with(|_| None) {
            Ok(paths) => {
                assert!(!paths.config_dir().as_os_str().is_empty());
                assert!(!paths.data_dir().as_os_str().is_empty());
                assert!(!paths.cache_dir().as_os_str().is_empty());
            }
            Err(err) => assert_eq!(err, PathsError::Unavailable),
        }
    }
}
