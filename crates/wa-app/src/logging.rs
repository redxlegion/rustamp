//! Diagnostics setup.

use anyhow::Context;
use std::ffi::OsString;
use std::fmt;
use tracing_subscriber::EnvFilter;

/// Environment variable that overrides the configured log level.
pub const ENV_LOG: &str = "WINAMP_RS_LOG";

/// Where the effective log directive came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogOrigin {
    /// The `--log-level` command-line flag.
    Flag,
    /// The `WINAMP_RS_LOG` environment variable.
    Environment,
    /// The `logging.level` configuration value.
    Config,
}

impl fmt::Display for LogOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Flag => f.write_str("the --log-level flag"),
            Self::Environment => write!(f, "the {ENV_LOG} environment variable"),
            Self::Config => f.write_str("the configured logging.level"),
        }
    }
}

/// Installs the global tracing subscriber.
///
/// Precedence: explicit `--log-level`, then `WINAMP_RS_LOG`, then the configured level.
/// Logs go to stderr so command output on stdout stays machine-readable.
pub fn init(level_override: Option<&str>, config_level: &str, json: bool) -> anyhow::Result<()> {
    let (directive, origin) =
        resolve_directive(level_override, config_level, |key| std::env::var_os(key));

    let filter = EnvFilter::try_new(&directive)
        .with_context(|| format!("invalid log directive {directive:?} from {origin}"))?;

    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(true);

    if json {
        builder.json().init();
    } else {
        builder.init();
    }

    Ok(())
}

/// Resolves the effective log directive and its origin.
fn resolve_directive<F>(
    level_override: Option<&str>,
    config_level: &str,
    env: F,
) -> (String, LogOrigin)
where
    F: Fn(&str) -> Option<OsString>,
{
    if let Some(level) = level_override {
        return (level.to_owned(), LogOrigin::Flag);
    }

    let from_env = env(ENV_LOG)
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.trim().is_empty());

    match from_env {
        Some(value) => (value, LogOrigin::Environment),
        None => (config_level.to_owned(), LogOrigin::Config),
    }
}

#[cfg(test)]
mod tests {
    use super::{ENV_LOG, LogOrigin, resolve_directive};
    use std::ffi::OsString;

    #[test]
    fn flag_takes_precedence_over_environment_and_configuration() {
        let (directive, origin) = resolve_directive(Some("debug"), "info", |key| {
            assert_eq!(key, ENV_LOG);
            Some(OsString::from("trace"))
        });

        assert_eq!(directive, "debug");
        assert_eq!(origin, LogOrigin::Flag);
    }

    #[test]
    fn environment_takes_precedence_over_configuration() {
        let (directive, origin) = resolve_directive(None, "info", |_| Some(OsString::from("warn")));

        assert_eq!(directive, "warn");
        assert_eq!(origin, LogOrigin::Environment);
    }

    #[test]
    fn empty_environment_value_falls_back_to_configuration() {
        for value in [OsString::from(""), OsString::from("   ")] {
            let (directive, origin) = resolve_directive(None, "info", |_| Some(value.clone()));
            assert_eq!(directive, "info");
            assert_eq!(origin, LogOrigin::Config);
        }
    }

    #[test]
    fn configuration_is_used_when_nothing_overrides_it() {
        let (directive, origin) = resolve_directive(None, "error", |_| None);

        assert_eq!(directive, "error");
        assert_eq!(origin, LogOrigin::Config);
    }

    #[test]
    fn origins_describe_themselves_for_diagnostics() {
        assert_eq!(LogOrigin::Flag.to_string(), "the --log-level flag");
        assert_eq!(
            LogOrigin::Environment.to_string(),
            "the WINAMP_RS_LOG environment variable"
        );
        assert_eq!(
            LogOrigin::Config.to_string(),
            "the configured logging.level"
        );
    }
}
