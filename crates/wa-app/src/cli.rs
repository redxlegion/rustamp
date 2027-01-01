//! Command-line interface definition.

use clap::{Parser, Subcommand};
use std::path::PathBuf;

/// Rust reimplementation of the Winamp desktop player.
#[derive(Debug, Parser)]
#[command(
    name = "rustamp",
    version,
    about = "Rust reimplementation of the Winamp desktop player.\n\nRunning `rustamp` without a command opens the desktop window."
)]
pub struct Cli {
    /// Override the log level (`trace`, `debug`, `info`, `warn`, `error`).
    ///
    /// Takes precedence over `RUSTAMP_LOG` and the configured level.
    #[arg(long, global = true, value_name = "LEVEL")]
    pub log_level: Option<String>,

    /// Emit logs as JSON lines instead of human-readable text.
    #[arg(long, global = true)]
    pub log_json: bool,

    /// Which canvas backend the windows use.
    ///
    /// `auto` uses the GPU when the machine has one, `gpu` asks for the
    /// GPU and falls back to the software canvas when it cannot be used,
    /// and `software` never touches the GPU.
    #[arg(long, global = true, value_name = "BACKEND")]
    pub backend: Option<BackendChoice>,

    /// Use a specific configuration file instead of the platform default.
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// The command to run. Omit it to open the desktop interface.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Which canvas backend the windows use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum BackendChoice {
    /// The GPU when the machine has one, the software canvas otherwise.
    #[default]
    Auto,
    /// The GPU, falling back to the software canvas when it cannot be used.
    Gpu,
    /// The Vulkan backend of the GPU.
    Vulkan,
    /// The OpenGL backend of the GPU.
    Gl,
    /// The software canvas. The GPU is not touched at all.
    Software,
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

    /// Decode a file and report what it contains.
    Probe {
        /// Audio file to inspect.
        path: PathBuf,

        /// Also seek to this frame and report where the decoder landed.
        #[arg(long, value_name = "FRAME")]
        seek: Option<u64>,
    },

    /// List audio output devices.
    Devices,

    /// Play audio files.
    Play {
        /// Files or `http(s)` URLs to play, in order.
        #[arg(required = true)]
        paths: Vec<PathBuf>,

        /// Play through a null sink instead of an audio device.
        #[arg(long)]
        null: bool,

        /// Output device identifier, as printed by `devices`.
        #[arg(long, value_name = "ID")]
        device: Option<String>,

        /// Output volume between 0.0 and 1.0.
        #[arg(long, value_name = "GAIN")]
        volume: Option<f32>,

        /// Stop after this many seconds.
        #[arg(long, value_name = "SECONDS")]
        max_seconds: Option<f64>,

        /// Read transport commands from standard input.
        #[arg(long)]
        stdin: bool,
    },

    /// Work with playlist files.
    Playlist {
        /// What to do.
        #[command(subcommand)]
        action: PlaylistAction,
    },

    /// Read and write the tags of an audio file.
    Tag {
        /// What to do.
        #[command(subcommand)]
        action: TagAction,
    },

    /// Work with the media library.
    Library {
        /// What to do.
        #[command(subcommand)]
        action: LibraryAction,
    },

    /// Work with plugins.
    Plugins {
        /// What to do.
        #[command(subcommand)]
        action: PluginsAction,
    },

    /// Start the desktop interface.
    Ui {
        /// Files to open in the playlist.
        paths: Vec<PathBuf>,

        /// Play through a null sink instead of an audio device.
        #[arg(long)]
        null: bool,

        /// Integer scale factor for the windows.
        #[arg(long, value_name = "N")]
        scale: Option<u32>,

        /// Render the four windows to this PNG and exit instead of opening windows.
        #[arg(long, value_name = "PATH")]
        snapshot: Option<PathBuf>,

        /// Load this skin file instead of the built-in default skin.
        #[arg(long, value_name = "PATH")]
        skin: Option<PathBuf>,
    },
}

/// Configuration subcommands.
#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Print the path of the configuration file.
    Path,

    /// Print the effective configuration as TOML.
    Show,

    /// Import settings from a Winamp `winamp.ini` file.
    ImportWinamp {
        /// The INI file to import.
        path: PathBuf,

        /// Write the imported settings to the configuration file.
        #[arg(long)]
        write: bool,
    },
}

/// Plugin subcommands.
#[derive(Debug, Subcommand)]
pub enum PluginsAction {
    /// Discover and load plugins, printing their category, id, name
    /// and status.
    List,
}

/// Media library subcommands.
#[derive(Debug, Subcommand)]
pub enum LibraryAction {
    /// Index audio files below the given folders.
    Scan {
        /// Folders to index.
        #[arg(required = true)]
        folders: Vec<PathBuf>,

        /// Use a specific library database instead of the platform default.
        #[arg(long, value_name = "PATH")]
        db: Option<PathBuf>,
    },

    /// Search the library.
    Search {
        /// Text to search for.
        query: String,

        /// Use a specific library database instead of the platform default.
        #[arg(long, value_name = "PATH")]
        db: Option<PathBuf>,

        /// Maximum number of results.
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },

    /// Print library statistics.
    Stats {
        /// Use a specific library database instead of the platform default.
        #[arg(long, value_name = "PATH")]
        db: Option<PathBuf>,
    },
}

/// Tag subcommands.
#[derive(Debug, Subcommand)]
#[allow(clippy::large_enum_variant)]
pub enum TagAction {
    /// Print the tags of an audio file.
    Get {
        /// Audio file to read.
        path: PathBuf,
    },

    /// Write tags into an audio file.
    ///
    /// Only the supplied fields change; the others keep what the file holds.
    Set {
        /// Audio file to write.
        path: PathBuf,

        /// Track title.
        #[arg(long, value_name = "TEXT")]
        title: Option<String>,

        /// Track artist; repeat the flag for several artists.
        #[arg(long, value_name = "TEXT")]
        artist: Vec<String>,

        /// Album title.
        #[arg(long, value_name = "TEXT")]
        album: Option<String>,

        /// Album artist.
        #[arg(long, value_name = "TEXT")]
        album_artist: Option<String>,

        /// Genre; repeat the flag for several genres.
        #[arg(long, value_name = "TEXT")]
        genre: Vec<String>,

        /// Release year.
        #[arg(long, value_name = "YEAR")]
        year: Option<u32>,

        /// Track number.
        #[arg(long, value_name = "N")]
        track: Option<u32>,

        /// Number of tracks on the album.
        #[arg(long, value_name = "N")]
        track_total: Option<u32>,

        /// Disc number.
        #[arg(long, value_name = "N")]
        disc: Option<u32>,

        /// Number of discs.
        #[arg(long, value_name = "N")]
        disc_total: Option<u32>,

        /// Free-form comment.
        #[arg(long, value_name = "TEXT")]
        comment: Option<String>,

        /// Composer.
        #[arg(long, value_name = "TEXT")]
        composer: Option<String>,

        /// International Standard Recording Code.
        #[arg(long, value_name = "CODE")]
        isrc: Option<String>,
    },
}

/// Playlist subcommands.
#[derive(Debug, Subcommand)]
pub enum PlaylistAction {
    /// Print the entries of a playlist file.
    Show {
        /// Playlist file to read (`.m3u`, `.m3u8` or `.pls`).
        path: PathBuf,
    },

    /// Write a playlist file containing the given tracks.
    Create {
        /// Playlist file to write.
        output: PathBuf,

        /// Tracks to include, in order.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
}

#[cfg(test)]
mod tests {
    use super::{BackendChoice, Cli, Command, ConfigAction, LibraryAction, PlaylistAction};
    use clap::{CommandFactory, Parser};

    #[test]
    fn the_program_is_called_rustamp() {
        assert_eq!(Cli::command().get_name(), "rustamp");
    }

    #[test]
    fn global_options_may_precede_the_subcommand() {
        let cli =
            Cli::try_parse_from(["rustamp", "--log-level", "debug", "doctor"]).expect("parse");
        assert_eq!(cli.log_level.as_deref(), Some("debug"));
        assert!(matches!(cli.command, Some(Command::Doctor)));
    }

    #[test]
    fn the_backend_can_be_chosen() {
        let cli = Cli::try_parse_from(["rustamp", "--backend", "software"]).expect("parse");
        assert_eq!(cli.backend, Some(BackendChoice::Software));
        let cli = Cli::try_parse_from(["rustamp", "ui", "--backend", "gpu"]).expect("parse");
        assert_eq!(cli.backend, Some(BackendChoice::Gpu));
        // Without the flag the backend is the machine's choice.
        let cli = Cli::try_parse_from(["rustamp"]).expect("parse");
        assert_eq!(cli.backend, None);
    }

    #[test]
    fn global_options_may_follow_the_subcommand() {
        let cli = Cli::try_parse_from(["rustamp", "config", "show", "--config", "/tmp/c.toml"])
            .expect("parse");
        assert_eq!(
            cli.config.as_deref(),
            Some(std::path::Path::new("/tmp/c.toml"))
        );
        assert!(matches!(
            cli.command,
            Some(Command::Config {
                action: ConfigAction::Show
            })
        ));
    }

    #[test]
    fn ui_accepts_a_skin_path() {
        let cli =
            Cli::try_parse_from(["rustamp", "ui", "--skin", "/tmp/theme.wsz"]).expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Ui {
                skin: Some(path),
                ..
            }) if path == std::path::Path::new("/tmp/theme.wsz")
        ));
    }

    #[test]
    fn ui_skin_defaults_to_none() {
        let cli = Cli::try_parse_from(["rustamp", "ui"]).expect("parse");
        assert!(matches!(cli.command, Some(Command::Ui { skin: None, .. })));
    }

    #[test]
    fn play_requires_at_least_one_path() {
        assert!(Cli::try_parse_from(["rustamp", "play"]).is_err());

        let cli = Cli::try_parse_from(["rustamp", "play", "a.flac", "--null"]).expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Play { null: true, .. })
        ));
    }

    #[test]
    fn probe_accepts_an_optional_seek_target() {
        let cli =
            Cli::try_parse_from(["rustamp", "probe", "a.flac", "--seek", "1000"]).expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Probe {
                seek: Some(1_000),
                ..
            })
        ));
    }

    #[test]
    fn playlist_subcommands_parse() {
        let cli = Cli::try_parse_from(["rustamp", "playlist", "show", "list.m3u"]).expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Playlist {
                action: PlaylistAction::Show { .. }
            })
        ));

        let cli = Cli::try_parse_from(["rustamp", "playlist", "create", "out.m3u", "a.flac"])
            .expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Playlist {
                action: PlaylistAction::Create { .. }
            })
        ));
    }

    #[test]
    fn library_subcommands_parse() {
        let cli =
            Cli::try_parse_from(["rustamp", "library", "scan", "/music", "--db", "/tmp/l.db"])
                .expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Library {
                action: LibraryAction::Scan { .. }
            })
        ));

        let cli = Cli::try_parse_from(["rustamp", "library", "search", "blue", "--limit", "5"])
            .expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Library {
                action: LibraryAction::Search { limit: 5, .. }
            })
        ));
    }

    #[test]
    fn config_import_parses() {
        let cli = Cli::try_parse_from([
            "rustamp",
            "config",
            "import-winamp",
            "winamp.ini",
            "--write",
        ])
        .expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Config {
                action: ConfigAction::ImportWinamp { write: true, .. }
            })
        ));
    }

    #[test]
    fn no_subcommand_parses() {
        let cli = Cli::try_parse_from(["rustamp"]).expect("parse");
        assert!(cli.command.is_none());
    }

    #[test]
    fn ui_subcommand_parses() {
        let cli = Cli::try_parse_from(["rustamp", "ui"]).expect("parse");
        assert!(matches!(
            cli.command,
            Some(Command::Ui {
                null: false,
                scale: None,
                snapshot: None,
                skin: None,
                ..
            })
        ));
    }

    #[test]
    fn unknown_subcommand_is_a_usage_error() {
        let err = Cli::try_parse_from(["rustamp", "frobnicate"]).expect_err("must fail");
        assert_eq!(err.kind(), clap::error::ErrorKind::InvalidSubcommand);
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn help_and_version_exit_successfully() {
        for flag in ["--help", "--version"] {
            let err = Cli::try_parse_from(["rustamp", flag]).expect_err("must fail");
            assert_eq!(err.exit_code(), 0, "{flag}");
        }
    }
}
