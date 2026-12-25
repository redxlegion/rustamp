//! Loading and saving configuration files.

use crate::schema::Config;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Sections the schema knows about; anything else in a file is preserved verbatim.
const KNOWN_SECTIONS: [&str; 6] = ["audio", "playback", "ui", "library", "logging", "plugins"];

/// Errors that prevent configuration from being read or written at all.
///
/// Malformed *content* is not an error: it is recovered from and reported through
/// [`Loaded::warnings`].
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The configuration file could not be read.
    #[error("failed to read configuration at {path}: {source}")]
    Read {
        /// Path that could not be read.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The configuration file could not be written.
    #[error("failed to write configuration at {path}: {source}")]
    Write {
        /// Path that could not be written.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The configuration could not be serialised.
    #[error("failed to serialize configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// A configuration value could not be parsed.
    #[error("failed to parse configuration: {0}")]
    Parse(#[from] toml::de::Error),

    /// A file that is not TOML could not be used.
    #[error("{path} is not usable: {reason}")]
    Invalid {
        /// Path that could not be used.
        path: PathBuf,
        /// Why it could not be used.
        reason: String,
    },
}

/// Where a loaded configuration came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSource {
    /// No file existed; defaults were used.
    Defaults,
    /// A file was read successfully.
    File,
    /// A file existed but was unusable; it was backed up and defaults were used.
    Recovered,
}

/// A configuration file: typed settings plus every key the schema does not know about.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigFile {
    config: Config,
    raw: toml::Table,
}

impl ConfigFile {
    /// Creates a file that contains only default settings.
    pub fn new() -> Self {
        Self {
            config: Config::default(),
            raw: toml::Table::new(),
        }
    }

    /// Returns the typed settings.
    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// Returns the typed settings for modification.
    pub const fn config_mut(&mut self) -> &mut Config {
        &mut self.config
    }

    /// Returns the top-level keys present in the file that the schema does not define.
    pub fn unknown_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .raw
            .keys()
            .filter(|key| !KNOWN_SECTIONS.contains(&key.as_str()))
            .cloned()
            .collect();
        keys.sort();
        keys
    }

    /// Merges a table the schema does not model into the file.
    ///
    /// Existing keys with the same name are overwritten; everything else is kept, and the
    /// table is written back on the next save.
    pub fn merge_unknown(&mut self, name: &str, table: toml::Table) {
        match self.raw.get_mut(name) {
            Some(toml::Value::Table(existing)) => merge(existing, table),
            _ => {
                self.raw.insert(name.to_owned(), toml::Value::Table(table));
            }
        }
    }

    /// Renders the file as TOML, preserving unknown keys and their values.
    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        let mut table = self.raw.clone();
        merge(&mut table, typed_table(&self.config)?);
        Ok(toml::to_string_pretty(&table)?)
    }
}

impl Default for ConfigFile {
    fn default() -> Self {
        Self::new()
    }
}

/// Result of loading configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The configuration file, including preserved unknown keys.
    pub file: ConfigFile,
    /// Where the configuration came from.
    pub source: ConfigSource,
    /// Human-readable descriptions of every recovery or correction that was applied.
    pub warnings: Vec<String>,
}

/// Loads configuration from `path`.
///
/// A missing file yields defaults. A malformed file is backed up next to the original
/// (with a `.bad` suffix) and defaults are used. Values outside the supported ranges are
/// reset to defaults. All deviations are reported in [`Loaded::warnings`]; only I/O
/// failures return an error.
pub fn load(path: &Path) -> Result<Loaded, ConfigError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Loaded {
                file: ConfigFile::new(),
                source: ConfigSource::Defaults,
                warnings: Vec::new(),
            });
        }
        Err(source) => {
            return Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    let raw: toml::Table = match toml::from_str(&text) {
        Ok(raw) => raw,
        Err(err) => {
            let mut warnings = vec![format!(
                "{} is not valid TOML ({err}); starting from defaults",
                path.display()
            )];
            match backup_corrupt(path) {
                Some(backup) => warnings.push(format!(
                    "backed up the unreadable file to {}",
                    backup.display()
                )),
                None => warnings.push("could not back up the unreadable file".to_owned()),
            }
            return Ok(Loaded {
                file: ConfigFile::new(),
                source: ConfigSource::Recovered,
                warnings,
            });
        }
    };

    let (mut config, mut warnings) = extract(&raw);
    warnings.extend(config.validate());

    Ok(Loaded {
        file: ConfigFile { config, raw },
        source: ConfigSource::File,
        warnings,
    })
}

/// Writes `file` to `path`, creating parent directories and replacing the target
/// atomically.
pub fn save(path: &Path, file: &ConfigFile) -> Result<(), ConfigError> {
    let text = file.to_toml_string()?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, text).map_err(|source| ConfigError::Write {
        path: temporary.clone(),
        source,
    })?;

    fs::rename(&temporary, path).map_err(|source| {
        let _ = fs::remove_file(&temporary);
        ConfigError::Write {
            path: path.to_path_buf(),
            source,
        }
    })
}

/// Reads the known sections out of a parsed file, falling back to defaults per section.
fn extract(raw: &toml::Table) -> (Config, Vec<String>) {
    let mut warnings = Vec::new();
    let config = Config {
        audio: section(raw, "audio", &mut warnings),
        playback: section(raw, "playback", &mut warnings),
        ui: section(raw, "ui", &mut warnings),
        library: section(raw, "library", &mut warnings),
        logging: section(raw, "logging", &mut warnings),
        plugins: section(raw, "plugins", &mut warnings),
    };
    (config, warnings)
}

/// Deserialises one section, reporting and skipping it when it is not usable.
fn section<T: serde::de::DeserializeOwned + Default>(
    raw: &toml::Table,
    name: &str,
    warnings: &mut Vec<String>,
) -> T {
    let Some(value) = raw.get(name) else {
        return T::default();
    };
    match value_to::<T>(value) {
        Ok(parsed) => parsed,
        Err(err) => {
            warnings.push(format!("invalid [{name}] section: {err}; using defaults"));
            T::default()
        }
    }
}

/// Converts a TOML value to a typed value.
///
/// Going through text keeps this independent of the value-conversion API of the `toml`
/// crate, which has changed shape across releases. Configuration is loaded once per
/// process, so the extra allocation is irrelevant.
fn value_to<T: serde::de::DeserializeOwned>(value: &toml::Value) -> Result<T, ConfigError> {
    let text = toml::to_string(value)?;
    Ok(toml::from_str(&text)?)
}

/// Serialises typed settings into a table.
fn typed_table(config: &Config) -> Result<toml::Table, ConfigError> {
    let text = toml::to_string_pretty(config)?;
    Ok(toml::from_str(&text)?)
}

/// Overlays `src` onto `dst`, keeping keys in `dst` that `src` does not define.
fn merge(dst: &mut toml::Table, src: toml::Table) {
    for (key, value) in src {
        let Some(existing) = dst.get_mut(&key).and_then(toml::Value::as_table_mut) else {
            dst.insert(key, value);
            continue;
        };

        if let toml::Value::Table(incoming) = value {
            merge(existing, incoming);
        } else {
            dst.insert(key, value);
        }
    }
}

/// Moves an unusable file aside so the next start does not keep failing on it.
fn backup_corrupt(path: &Path) -> Option<PathBuf> {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".bad");
    let backup = PathBuf::from(backup);
    fs::rename(path, &backup).ok().map(|()| backup)
}

#[cfg(test)]
mod tests {
    use super::{ConfigFile, ConfigSource, load, save};
    use crate::schema::{AudioConfig, Config};
    use std::fs;
    use std::path::Path;
    use wa_core::Volume;

    fn write(path: &Path, contents: &str) {
        fs::write(path, contents).expect("write fixture");
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");

        let loaded = load(&path).expect("load");

        assert_eq!(loaded.source, ConfigSource::Defaults);
        assert_eq!(loaded.file.config(), &Config::default());
        assert_eq!(loaded.warnings, Vec::<String>::new());
        assert!(!path.exists(), "loading must not create a file");
    }

    #[test]
    fn saved_defaults_reload_unchanged() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");

        save(&path, &ConfigFile::new()).expect("save");
        let loaded = load(&path).expect("load");

        assert_eq!(loaded.source, ConfigSource::File);
        assert_eq!(loaded.file.config(), &Config::default());
        assert_eq!(loaded.warnings, Vec::<String>::new());
    }

    #[test]
    fn modified_settings_survive_a_round_trip() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");

        let mut file = ConfigFile::new();
        file.config_mut().audio = AudioConfig {
            host: Some("alsa".to_owned()),
            device_id: Some("dev-1".to_owned()),
            buffer_ms: 120,
            prebuffer_ms: 100,
            volume: Volume::new(0.25),
            ..AudioConfig::default()
        };
        save(&path, &file).expect("save");

        let loaded = load(&path).expect("load");

        assert_eq!(loaded.file.config().audio.host.as_deref(), Some("alsa"));
        assert_eq!(
            loaded.file.config().audio.device_id.as_deref(),
            Some("dev-1")
        );
        assert_eq!(loaded.file.config().audio.buffer_ms, 120);
        assert_eq!(loaded.file.config().audio.volume, Volume::new(0.25));
    }

    #[test]
    fn unknown_keys_are_preserved_across_a_save() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");
        write(
            &path,
            r#"
future_feature = true

[audio]
volume = 0.5
experimental_dsp = "on"

[future]
answer = 42
"#,
        );

        let mut loaded = load(&path).expect("load");
        assert_eq!(loaded.source, ConfigSource::File);
        assert_eq!(loaded.file.unknown_keys(), vec!["future", "future_feature"]);
        assert_eq!(loaded.file.config().audio.volume, Volume::new(0.5));

        loaded.file.config_mut().audio.volume = Volume::new(0.75);
        save(&path, &loaded.file).expect("save");

        let text = fs::read_to_string(&path).expect("read back");
        assert!(text.contains("future_feature = true"), "{text}");
        assert!(text.contains("experimental_dsp = \"on\""), "{text}");
        assert!(text.contains("answer = 42"), "{text}");
        assert!(text.contains("volume = 0.75"), "{text}");

        let reloaded = load(&path).expect("reload");
        assert_eq!(reloaded.file.config().audio.volume, Volume::new(0.75));
        assert_eq!(
            reloaded.file.unknown_keys(),
            vec!["future", "future_feature"]
        );
    }

    #[test]
    fn corrupt_file_is_backed_up_and_defaults_are_used() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");
        write(&path, "this is not = = toml");

        let loaded = load(&path).expect("load");

        assert_eq!(loaded.source, ConfigSource::Recovered);
        assert_eq!(loaded.file.config(), &Config::default());
        assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
        assert!(!path.exists(), "the corrupt file must be moved aside");
        assert!(dir.path().join("config.toml.bad").exists());
    }

    #[test]
    fn invalid_section_type_falls_back_to_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");
        write(&path, "audio = 5\n\n[ui]\nscale = 2\n");

        let loaded = load(&path).expect("load");

        assert_eq!(loaded.source, ConfigSource::File);
        assert_eq!(loaded.file.config().audio, AudioConfig::default());
        assert_eq!(loaded.file.config().ui.scale, 2);
        assert!(
            loaded.warnings.iter().any(|w| w.contains("[audio]")),
            "{:?}",
            loaded.warnings
        );
    }

    #[test]
    fn out_of_range_values_are_reported_and_reset() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");
        write(&path, "[audio]\nbuffer_ms = 999999\n");

        let loaded = load(&path).expect("load");

        assert_eq!(loaded.file.config().audio.buffer_ms, 0);
        assert!(
            loaded.warnings.iter().any(|w| w.contains("buffer_ms")),
            "{:?}",
            loaded.warnings
        );
    }

    #[test]
    fn save_creates_missing_parent_directories() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("nested").join("deeper").join("config.toml");

        save(&path, &ConfigFile::new()).expect("save");

        assert!(path.exists());
        assert!(!path.with_extension("toml.tmp").exists());
    }

    #[test]
    fn unreadable_path_is_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        // A directory where a file is expected: reading it fails with a non-NotFound error.
        let path = dir.path().join("config.toml");
        fs::create_dir(&path).expect("create directory");

        let err = load(&path).expect_err("reading a directory must fail");

        assert!(matches!(err, super::ConfigError::Read { .. }), "{err}");
    }
}
