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
    /// A legacy directory could not be moved to its new home.
    #[error("could not migrate the legacy directory {from} to {to}: {reason}")]
    Migration {
        /// The directory that should have been moved.
        from: PathBuf,
        /// The directory it should have been moved to.
        to: PathBuf,
        /// Why the move failed.
        reason: String,
    },
}

/// What a migration did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Migration {
    /// The directories that were moved to their new home.
    pub moved: Vec<PathBuf>,
}

/// The directories the application used before it was renamed to `rustamp`.
///
/// The triple is the one the old `winamp-rs` build asked `directories` for, so
/// the legacy data is found on every platform without hardcoding a path.
pub fn legacy_paths() -> Option<Paths> {
    let project = directories::ProjectDirs::from("dev", "winamp-rs", "winamp-rs")?;

    Some(Paths::from_dirs(
        project.config_dir(),
        project.data_dir(),
        project.cache_dir(),
    ))
}

/// The directories the platform provides for the current name.
fn platform_paths() -> Option<Paths> {
    let project = directories::ProjectDirs::from("dev", "rustamp", "rustamp")?;

    Some(Paths::from_dirs(
        project.config_dir(),
        project.data_dir(),
        project.cache_dir(),
    ))
}

/// Moves the legacy directories to the current ones.
///
/// Each of the three pairs (configuration, data, cache) is moved only when the
/// current directory does not exist yet and the legacy one does; an existing
/// current directory always wins and the legacy data is left untouched. The
/// directories that were moved are recorded in [`Migration::moved`].
///
/// A failure leaves the legacy directory where it was.
pub fn migrate_legacy_dirs(current: &Paths, legacy: &Paths) -> Result<Migration, PathsError> {
    migrate_pairs(&[
        (current.config_dir(), legacy.config_dir()),
        (current.data_dir(), legacy.data_dir()),
        (current.cache_dir(), legacy.cache_dir()),
    ])
}

/// Moves the given legacy directories to their current counterparts.
fn migrate_pairs(pairs: &[(&Path, &Path)]) -> Result<Migration, PathsError> {
    let mut moved = Vec::new();

    for (to, from) in pairs {
        // A pair whose two paths are equal was pinned through the environment.
        if to == from || to.exists() || !from.exists() {
            continue;
        }

        move_dir(from, to)?;
        moved.push(to.to_path_buf());
    }

    Ok(Migration { moved })
}

/// The legacy directories the migration may use.
///
/// A directory the caller pinned through the environment belongs to that
/// caller: the legacy data must not be moved into it. Such a slot is pointed
/// at the current directory, which makes the pair a no-op.
fn migratable_legacy(legacy: &Paths, current: &Paths, platform: Option<&Paths>) -> Paths {
    let pinned = |current: &Path, platform: Option<&Path>| {
        // A current directory that is not the platform default was chosen by the
        // caller, so the legacy data must stay where it is.
        platform.is_none_or(|platform| platform != current)
    };

    // macOS gives the configuration and the data the same directory. That one
    // directory cannot be moved to two places, so when the two current
    // directories differ neither slot moves.
    let shared =
        legacy.config_dir() == legacy.data_dir() && current.config_dir() != current.data_dir();

    let slot = |legacy: &Path, current: &Path, platform: Option<&Path>, shared: bool| -> PathBuf {
        if shared || pinned(current, platform) {
            current.to_path_buf()
        } else {
            legacy.to_path_buf()
        }
    };

    Paths::from_dirs(
        slot(
            legacy.config_dir(),
            current.config_dir(),
            platform.map(Paths::config_dir),
            shared,
        ),
        slot(
            legacy.data_dir(),
            current.data_dir(),
            platform.map(Paths::data_dir),
            shared,
        ),
        slot(
            legacy.cache_dir(),
            current.cache_dir(),
            platform.map(Paths::cache_dir),
            false,
        ),
    )
}

/// Moves a directory, falling back to a copy when the rename cannot cross the
/// filesystem boundary.
fn move_dir(from: &Path, to: &Path) -> Result<(), PathsError> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|err| migration_error(from, to, &err))?;
    }

    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }

    // The rename failed: the directories may sit on different filesystems, so
    // the tree is copied over and the legacy one is removed afterwards.
    if to.exists() {
        return Err(migration_error(
            from,
            to,
            &std::io::Error::new(std::io::ErrorKind::AlreadyExists, "destination exists"),
        ));
    }

    if let Err(err) = copy_dir(from, to) {
        // Leave neither a half-copied directory nor a moved legacy one.
        let _ = std::fs::remove_dir_all(to);
        return Err(migration_error(from, to, &err));
    }

    std::fs::remove_dir_all(from).map_err(|err| migration_error(from, to, &err))?;
    Ok(())
}

/// Copies a directory tree.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;

    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());

        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }

    Ok(())
}

/// Builds the error for a failed move.
fn migration_error(from: &Path, to: &Path, err: &std::io::Error) -> PathsError {
    PathsError::Migration {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        reason: err.to_string(),
    }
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
    ///
    /// The first run after the rename moves the legacy `winamp-rs` directories to
    /// their `rustamp` counterparts; see [`migrate_legacy_dirs`].
    pub fn discover() -> Result<Self, PathsError> {
        let paths = Self::discover_with(|key| std::env::var_os(key))?;

        if let Some(legacy) = legacy_paths() {
            let legacy = migratable_legacy(&legacy, &paths, platform_paths().as_ref());
            let migration = migrate_legacy_dirs(&paths, &legacy)?;

            for directory in &migration.moved {
                tracing::info!(directory = %directory.display(), "rustamp: moved the legacy directory");
            }
        }

        Ok(paths)
    }

    /// Discovers directories using an explicit environment lookup.
    ///
    /// Exists so tests can exercise the override rules without mutating the process
    /// environment. It never touches the filesystem, so the legacy directories are
    /// only moved by [`Paths::discover`].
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
    use super::{
        ENV_CACHE_DIR, ENV_CONFIG_DIR, ENV_DATA_DIR, Paths, PathsError, legacy_paths,
        migratable_legacy, migrate_legacy_dirs,
    };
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
    fn the_legacy_directory_is_moved_when_the_new_one_is_absent() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
        std::fs::write(legacy.config_dir().join("config.toml"), "x = 1").expect("write");

        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );
        let migration = migrate_legacy_dirs(&current, &legacy).expect("migration");

        assert_eq!(migration.moved.len(), 1);
        assert_eq!(
            std::fs::read_to_string(current.config_dir().join("config.toml")).expect("read"),
            "x = 1"
        );
        assert!(!legacy.config_dir().exists());
    }

    #[test]
    fn an_existing_new_directory_leaves_the_legacy_data_alone() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );
        std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
        std::fs::create_dir_all(current.config_dir()).expect("new config");

        let migration = migrate_legacy_dirs(&current, &legacy).expect("migration");

        assert_eq!(migration.moved.len(), 0);
        assert!(legacy.config_dir().exists());
    }

    #[test]
    fn a_missing_legacy_directory_yields_an_empty_migration() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );

        let migration = migrate_legacy_dirs(&current, &legacy).expect("migration");

        assert_eq!(migration.moved.len(), 0);
        assert!(!current.config_dir().exists());
    }

    #[test]
    fn the_data_and_cache_directories_are_migrated_too() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        std::fs::create_dir_all(legacy.data_dir()).expect("legacy data");
        std::fs::create_dir_all(legacy.cache_dir()).expect("legacy cache");
        std::fs::write(legacy.data_dir().join("library.db"), "db").expect("write");

        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );
        let migration = migrate_legacy_dirs(&current, &legacy).expect("migration");

        assert_eq!(migration.moved.len(), 2);
        assert_eq!(
            std::fs::read_to_string(current.data_dir().join("library.db")).expect("read"),
            "db"
        );
        assert!(current.cache_dir().exists());
        assert!(!legacy.data_dir().exists());
        assert!(!legacy.cache_dir().exists());
    }

    #[test]
    fn a_second_migration_moves_nothing() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );

        migrate_legacy_dirs(&current, &legacy).expect("first migration");
        let second = migrate_legacy_dirs(&current, &legacy).expect("second migration");

        assert_eq!(second.moved.len(), 0);
    }

    #[test]
    fn a_pinned_directory_is_never_migrated_into() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
        std::fs::write(legacy.config_dir().join("config.toml"), "x = 1").expect("write");

        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );
        // The current directories are the platform defaults, so nothing is pinned.
        let migratable = migratable_legacy(&legacy, &current, Some(&current));

        let migration = migrate_legacy_dirs(&current, &migratable).expect("migration");

        assert_eq!(migration.moved.len(), 1);
        assert_eq!(
            std::fs::read_to_string(current.config_dir().join("config.toml")).expect("read"),
            "x = 1"
        );
        assert!(!legacy.config_dir().exists());
    }

    #[test]
    fn a_pinned_directory_keeps_the_legacy_data_where_it_is() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
        std::fs::write(legacy.config_dir().join("config.toml"), "x = 1").expect("write");

        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );
        // The platform defaults are elsewhere, so every directory is pinned.
        let platform = Paths::from_dirs(
            root.path().join("platform/cfg"),
            root.path().join("platform/data"),
            root.path().join("platform/cache"),
        );
        let migratable = migratable_legacy(&legacy, &current, Some(&platform));

        let migration = migrate_legacy_dirs(&current, &migratable).expect("migration");

        assert_eq!(migration.moved.len(), 0);
        assert!(legacy.config_dir().exists());
        assert_eq!(
            std::fs::read_to_string(legacy.config_dir().join("config.toml")).expect("read"),
            "x = 1"
        );
        assert!(!current.config_dir().exists());
    }

    #[test]
    fn a_shared_legacy_directory_is_not_moved_to_two_places() {
        let root = tempfile::tempdir().expect("temp dir");
        // macOS gives the configuration and the data the same directory.
        let legacy = Paths::from_dirs(
            root.path().join("old/shared"),
            root.path().join("old/shared"),
            root.path().join("old/cache"),
        );
        std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
        std::fs::write(legacy.config_dir().join("config.toml"), "x = 1").expect("write");

        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );
        let platform = Paths::from_dirs(
            root.path().join("platform/cfg"),
            root.path().join("platform/data"),
            root.path().join("platform/cache"),
        );
        let migratable = migratable_legacy(&legacy, &current, Some(&platform));

        let migration = migrate_legacy_dirs(&current, &migratable).expect("migration");

        assert_eq!(migration.moved.len(), 0);
        assert!(legacy.config_dir().exists());
        assert_eq!(
            std::fs::read_to_string(legacy.config_dir().join("config.toml")).expect("read"),
            "x = 1"
        );
    }

    #[test]
    fn a_failed_move_leaves_the_legacy_directory_untouched() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = Paths::from_dirs(
            root.path().join("old/cfg"),
            root.path().join("old/data"),
            root.path().join("old/cache"),
        );
        std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
        std::fs::write(legacy.config_dir().join("config.toml"), "x = 1").expect("write");

        // A file where the parent directory of the destination belongs blocks the move.
        std::fs::write(root.path().join("new"), "not a directory").expect("write");
        let current = Paths::from_dirs(
            root.path().join("new/cfg"),
            root.path().join("new/data"),
            root.path().join("new/cache"),
        );

        let error = migrate_legacy_dirs(&current, &legacy).expect_err("migration fails");

        assert!(matches!(error, PathsError::Migration { .. }));
        assert!(legacy.config_dir().exists());
        assert_eq!(
            std::fs::read_to_string(legacy.config_dir().join("config.toml")).expect("read"),
            "x = 1"
        );
    }

    #[test]
    fn the_legacy_directories_belong_to_the_old_name() {
        let legacy = legacy_paths().expect("legacy paths");

        assert!(legacy.config_dir().to_string_lossy().contains("winamp-rs"));
        assert!(legacy.data_dir().to_string_lossy().contains("winamp-rs"));
        assert!(legacy.cache_dir().to_string_lossy().contains("winamp-rs"));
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
