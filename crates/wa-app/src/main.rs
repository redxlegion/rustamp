//! Application entry point.
//!
//! The binary wires configuration, diagnostics and (from milestone 2) the audio engine
//! and player core together. It owns process-level concerns only: argument parsing,
//! logging setup, exit codes, and dispatching to commands.

#![forbid(unsafe_code)]

mod cli;
mod commands;
mod logging;

use clap::Parser;
use std::process::ExitCode;

/// Process exit codes.
///
/// Documented in `docs/development/conventions.md`; keep both in sync.
mod exit {
    /// The command succeeded.
    pub const OK: u8 = 0;
    /// The command failed at runtime.
    pub const FAILURE: u8 = 1;
    /// The command line was invalid (also used by the argument parser).
    pub const USAGE: u8 = 2;
    /// Configuration or application directories could not be read or written.
    pub const CONFIG: u8 = 3;
}

fn main() -> ExitCode {
    let cli = match cli::Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            // `print` writes help and version to stdout and usage errors to stderr.
            let _ = err.print();
            return ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(exit::USAGE));
        }
    };

    match commands::run(&cli) {
        Ok(()) => ExitCode::from(exit::OK),
        Err(err) => {
            // Logging may not be initialised yet (for example when the configuration
            // file cannot be read), so the message is also written to stderr.
            tracing::error!(error = %err, "command failed");
            eprintln!("error: {err:#}");
            ExitCode::from(classify(&err))
        }
    }
}

/// Maps an error to a process exit code.
fn classify(err: &anyhow::Error) -> u8 {
    let is_config = err.chain().any(|cause| {
        cause.downcast_ref::<wa_config::ConfigError>().is_some()
            || cause.downcast_ref::<wa_config::PathsError>().is_some()
    });
    if is_config {
        exit::CONFIG
    } else {
        exit::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::{classify, exit};
    use wa_config::{ConfigError, PathsError};

    #[test]
    fn configuration_failures_map_to_the_config_exit_code() {
        let err = anyhow::Error::new(PathsError::Unavailable);
        assert_eq!(classify(&err), exit::CONFIG);

        let io = std::io::Error::other("boom");
        let err = anyhow::Error::new(ConfigError::Read {
            path: "/tmp/config.toml".into(),
            source: io,
        })
        .context("while starting");
        assert_eq!(classify(&err), exit::CONFIG);
    }

    #[test]
    fn other_failures_map_to_the_generic_exit_code() {
        let err = anyhow::anyhow!("something else went wrong");
        assert_eq!(classify(&err), exit::FAILURE);
    }
}
