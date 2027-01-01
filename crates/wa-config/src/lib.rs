//! Configuration schema, persistence and platform paths.
//!
//! The canonical format is TOML ([ADR-0010](../../../../docs/architecture/adr/0010-config-errors-logging.md)).
//! Loading never fails because of bad content: a corrupt or partially invalid file is
//! backed up, defaults are used, and every deviation is reported as a warning so the
//! application can surface it. Keys the schema does not know about are preserved and
//! written back unchanged, so a newer configuration file is never silently downgraded.

#![forbid(unsafe_code)]

mod io;
mod paths;
mod schema;
mod winamp_ini;

pub use io::{ConfigError, ConfigFile, ConfigSource, Loaded, load, save};
pub use paths::{Migration, Paths, PathsError, legacy_paths, migrate_legacy_dirs};
pub use schema::{
    AudioConfig, Config, LibraryConfig, LoggingConfig, PlaybackConfig, PluginsConfig, UiConfig,
    WindowPlacement,
};
pub use winamp_ini::{ImportReport, WINAMP_SECTION, import, import_text};
