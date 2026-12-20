//! Command implementations.

use crate::cli::{Cli, Command, ConfigAction};
use crate::logging;
use anyhow::Context;
use std::path::Path;
use wa_config::{ConfigSource, Loaded, Paths};

/// Runs the command selected on the command line.
pub fn run(cli: &Cli) -> anyhow::Result<()> {
    let paths = Paths::discover().context("failed to determine application directories")?;
    let config_path = cli.config.clone().unwrap_or_else(|| paths.config_file());

    let loaded = wa_config::load(&config_path).with_context(|| {
        format!(
            "failed to load configuration from {}",
            config_path.display()
        )
    })?;

    let config = loaded.file.config();
    logging::init(
        cli.log_level.as_deref(),
        &config.logging.level,
        cli.log_json || config.logging.json,
    )?;

    for warning in &loaded.warnings {
        tracing::warn!(%warning, "configuration was adjusted");
    }

    match &cli.command {
        Command::Version => print_version(),
        Command::Config { action } => match action {
            ConfigAction::Path => println!("{}", config_path.display()),
            ConfigAction::Show => {
                let text = loaded
                    .file
                    .to_toml_string()
                    .context("failed to render configuration")?;
                print!("{text}");
            }
        },
        Command::Doctor => doctor(&paths, &config_path, &loaded),
    }

    Ok(())
}

/// Prints the application name and version.
fn print_version() {
    println!("winamp-rs {}", env!("CARGO_PKG_VERSION"));
}

/// Prints environment, configuration and runtime status.
fn doctor(paths: &Paths, config_path: &Path, loaded: &Loaded) {
    let source = match loaded.source {
        ConfigSource::Defaults => "defaults (no file yet)",
        ConfigSource::File => "file",
        ConfigSource::Recovered => "recovered (file was unusable)",
    };
    let config = loaded.file.config();
    let unknown = loaded.file.unknown_keys();

    println!("winamp-rs {}", env!("CARGO_PKG_VERSION"));
    println!("config file: {} ({source})", config_path.display());
    println!("config warnings: {}", loaded.warnings.len());
    println!("unknown config keys: {}", unknown.len());
    println!("data dir: {}", paths.data_dir().display());
    println!("cache dir: {}", paths.cache_dir().display());
    println!("log level: {}", config.logging.level);
    println!("audio output: not implemented (milestone M2)");
    println!("playback: not implemented (milestone M2)");
}
