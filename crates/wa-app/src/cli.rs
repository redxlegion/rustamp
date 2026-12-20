//! Command-line interface definition.

use clap::{Parser, Subcommand};
use std::path::PathBuf;

/// Rust reimplementation of the Winamp desktop player.
#[derive(Debug, Parser)]
#[command(name = "winamp-rs", version, about, long_about = None)]
pub struct Cli {
    /// Override the log level (`trace`, `debug`, `info`, `warn`, `error`).
    ///
    /// Takes precedence over `WINAMP_RS_LOG` and the configured level.
    #[arg(long, global = true, value_name = "LEVEL")]
    pub log_level: Option<String>,

    /// Emit logs as JSON lines instead of human-readable text.
    #[arg(long, global = true)]
    pub log_json: bool,

    /// Use a specific configuration file instead of the platform default.
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// The command to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Top-level commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Print version information.
    Version,

    /// Inspect the configuration.
    Config {
        /// What to show.
        #[command(subcommand)]
        action: ConfigAction,
    },

    /// Report environment, configuration and runtime status.
    Doctor,
}

/// Configuration subcommands.
#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Print the path of the configuration file.
    Path,

    /// Print the effective configuration as TOML.
    Show,
}

#[cfg(test)]
mod tests {
    use super::{Cli, Command, ConfigAction};
    use clap::Parser;

    #[test]
    fn global_options_may_precede_the_subcommand() {
        let cli =
            Cli::try_parse_from(["winamp-rs", "--log-level", "debug", "doctor"]).expect("parse");
        assert_eq!(cli.log_level.as_deref(), Some("debug"));
        assert!(matches!(cli.command, Command::Doctor));
    }

    #[test]
    fn global_options_may_follow_the_subcommand() {
        let cli = Cli::try_parse_from(["winamp-rs", "config", "show", "--config", "/tmp/c.toml"])
            .expect("parse");
        assert_eq!(
            cli.config.as_deref(),
            Some(std::path::Path::new("/tmp/c.toml"))
        );
        assert!(matches!(
            cli.command,
            Command::Config {
                action: ConfigAction::Show
            }
        ));
    }

    #[test]
    fn missing_subcommand_is_a_usage_error() {
        let err = Cli::try_parse_from(["winamp-rs"]).expect_err("must fail");
        assert_eq!(
            err.kind(),
            clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        );
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn unknown_subcommand_is_a_usage_error() {
        let err = Cli::try_parse_from(["winamp-rs", "frobnicate"]).expect_err("must fail");
        assert_eq!(err.kind(), clap::error::ErrorKind::InvalidSubcommand);
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn help_and_version_exit_successfully() {
        for flag in ["--help", "--version"] {
            let err = Cli::try_parse_from(["winamp-rs", flag]).expect_err("must fail");
            assert_eq!(err.exit_code(), 0, "{flag}");
        }
    }
}
