//! Typed configuration schema.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use wa_core::{Pan, Volume};

/// Highest accepted output buffer size, in milliseconds.
pub const MAX_BUFFER_MS: u32 = 2_000;
/// Highest accepted crossfade window, in milliseconds.
pub const MAX_CROSSFADE_MS: u32 = 10_000;
/// Highest accepted interface scale factor.
pub const MAX_UI_SCALE: u32 = 4;

/// Application configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Audio device and output settings.
    pub audio: AudioConfig,
    /// Playback behaviour.
    pub playback: PlaybackConfig,
    /// User interface preferences.
    pub ui: UiConfig,
    /// Media library settings.
    pub library: LibraryConfig,
    /// Diagnostics settings.
    pub logging: LoggingConfig,
    /// Plugin host settings.
    pub plugins: PluginsConfig,
}

impl Config {
    /// Resets out-of-range values to their defaults and describes every change.
    ///
    /// Returns an empty vector when nothing had to be corrected.
    pub fn validate(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();

        if self.audio.buffer_ms > MAX_BUFFER_MS {
            warnings.push(format!(
                "audio.buffer_ms = {} exceeds {MAX_BUFFER_MS}; using default",
                self.audio.buffer_ms
            ));
            self.audio.buffer_ms = AudioConfig::default().buffer_ms;
        }

        if self.audio.prebuffer_ms > MAX_BUFFER_MS {
            warnings.push(format!(
                "audio.prebuffer_ms = {} exceeds {MAX_BUFFER_MS}; using default",
                self.audio.prebuffer_ms
            ));
            self.audio.prebuffer_ms = AudioConfig::default().prebuffer_ms;
        }

        if self.audio.buffer_ms > 0 && self.audio.prebuffer_ms > self.audio.buffer_ms {
            warnings.push(format!(
                "audio.prebuffer_ms = {} exceeds audio.buffer_ms = {}; using default",
                self.audio.prebuffer_ms, self.audio.buffer_ms
            ));
            self.audio.prebuffer_ms = AudioConfig::default().prebuffer_ms;
        }

        if self.playback.crossfade_ms > MAX_CROSSFADE_MS {
            warnings.push(format!(
                "playback.crossfade_ms = {} exceeds {MAX_CROSSFADE_MS}; using default",
                self.playback.crossfade_ms
            ));
            self.playback.crossfade_ms = PlaybackConfig::default().crossfade_ms;
        }

        if !(0.5..=2.0).contains(&self.playback.speed) {
            warnings.push(format!(
                "playback.speed = {} is outside 0.5..=2.0; clamped to the range",
                self.playback.speed
            ));
            self.playback.speed = if self.playback.speed.is_finite() {
                self.playback.speed.clamp(0.5, 2.0)
            } else {
                PlaybackConfig::default().speed
            };
        }

        if self.ui.scale == 0 || self.ui.scale > MAX_UI_SCALE {
            warnings.push(format!(
                "ui.scale = {} is outside 1..={MAX_UI_SCALE}; using default",
                self.ui.scale
            ));
            self.ui.scale = UiConfig::default().scale;
        }

        if !matches!(
            self.logging.level.to_ascii_lowercase().as_str(),
            "trace" | "debug" | "info" | "warn" | "error"
        ) {
            warnings.push(format!(
                "logging.level = {:?} is not a known level; using default",
                self.logging.level
            ));
            self.logging.level = LoggingConfig::default().level;
        }

        warnings
    }
}

/// Audio device and output settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Preferred audio host (for example `alsa`, `pipewire`, `wasapi`, `coreaudio`).
    ///
    /// `None` selects the platform default host.
    pub host: Option<String>,
    /// Stable identifier of the output device; `None` selects the system default.
    pub device_id: Option<String>,
    /// Requested output buffer size in milliseconds; `0` uses the device default.
    pub buffer_ms: u32,
    /// Prebuffer target in milliseconds.
    pub prebuffer_ms: u32,
    /// Output volume.
    pub volume: Volume,
    /// Stereo balance.
    pub pan: Pan,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            host: None,
            device_id: None,
            buffer_ms: 0,
            prebuffer_ms: 150,
            volume: Volume::UNITY,
            pan: Pan::CENTER,
        }
    }
}

/// Playback behaviour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackConfig {
    /// Play consecutive tracks without a gap.
    pub gapless: bool,
    /// Crossfade window in milliseconds; `0` disables crossfading.
    pub crossfade_ms: u32,
    /// Playback speed, 0.5×–2.0×.
    pub speed: f32,
    /// Apply replay gain when available.
    pub replay_gain: bool,
    /// Replay gain preamp in decibels.
    pub replay_gain_preamp_db: f32,
    /// Prefer album replay gain over track replay gain when available.
    pub replay_gain_album: bool,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            gapless: true,
            crossfade_ms: 0,
            speed: 1.0,
            replay_gain: false,
            replay_gain_preamp_db: 0.0,
            replay_gain_album: false,
        }
    }
}

/// Plugin host settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginsConfig {
    /// Refuse to load plugins; built-in behaviour only.
    pub safe_mode: bool,
    /// Plugin file names (without the extension) permitted to load; empty
    /// allows every discovered plugin.
    ///
    /// The file name is the name the host knows before it opens the library,
    /// so a plugin that is not listed never runs its code.
    pub allowlist: Vec<String>,
    /// Id of the preferred output plugin; `None` selects the built-in output.
    ///
    /// This is the id the plugin declares in its header, not the file name
    /// the allowlist uses.
    pub output: Option<String>,
    /// Per-plugin settings, keyed by plugin id, seeded into host services.
    ///
    /// The key is the id the plugin declares in its header, not the file
    /// name the allowlist uses.
    pub settings: BTreeMap<String, BTreeMap<String, String>>,
}

/// User interface preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// Name of the active skin.
    pub skin: String,
    /// Integer scale factor applied to skinned windows.
    pub scale: u32,
    /// Keep windows above other applications.
    pub always_on_top: bool,
    /// Locale of the interface strings, for example `de`.
    ///
    /// `None` selects English.
    pub locale: Option<String>,
    /// Where the windows were the last time the application closed.
    ///
    /// The windows come back where they were.
    pub window_positions: Vec<WindowPlacement>,
}

/// The place of one window on the screen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPlacement {
    /// Which window it is: `main`, `equalizer`, `playlist` or `visualization`.
    pub window: String,
    /// The left edge of the window, in physical pixels.
    pub x: i32,
    /// The top edge of the window, in physical pixels.
    pub y: i32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            skin: "default".to_owned(),
            scale: 1,
            always_on_top: false,
            locale: None,
            window_positions: Vec::new(),
        }
    }
}

/// Media library settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    /// Directories indexed by the media library.
    pub folders: Vec<String>,
    /// Watch indexed directories for changes.
    pub watch: bool,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            watch: true,
        }
    }
}

/// Diagnostics settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    /// Default log level (`trace`, `debug`, `info`, `warn`, `error`).
    pub level: String,
    /// Emit logs as JSON lines instead of human-readable text.
    pub json: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".to_owned(),
            json: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AudioConfig, Config, LoggingConfig, PlaybackConfig, PluginsConfig, UiConfig,
        WindowPlacement,
    };
    use std::collections::BTreeMap;
    use wa_core::{Pan, Volume};

    #[test]
    fn the_window_positions_round_trip_through_toml() {
        let config = Config {
            ui: UiConfig {
                window_positions: vec![
                    WindowPlacement {
                        window: "main".to_owned(),
                        x: 120,
                        y: 40,
                    },
                    WindowPlacement {
                        window: "playlist".to_owned(),
                        x: 120,
                        y: 280,
                    },
                ],
                ..UiConfig::default()
            },
            ..Config::default()
        };

        let text = toml::to_string_pretty(&config).expect("serialise config");
        let parsed: Config = toml::from_str(&text).expect("deserialise config");
        assert_eq!(parsed.ui.window_positions, config.ui.window_positions);
    }

    #[test]
    fn plugin_defaults_are_sane() {
        let config = Config::default();
        assert!(!config.plugins.safe_mode);
        assert_eq!(config.plugins.allowlist, Vec::<String>::new());
        assert_eq!(config.plugins.output, None);
        assert_eq!(config.plugins.settings, BTreeMap::new());
        assert!(!config.playback.replay_gain_album);
    }

    #[test]
    fn plugins_section_round_trips_through_toml() {
        let mut settings = BTreeMap::new();
        let mut sample = BTreeMap::new();
        sample.insert("enabled".to_owned(), "true".to_owned());
        sample.insert("gain_db".to_owned(), "3.0".to_owned());
        settings.insert("sample-dsp".to_owned(), sample);

        let config = Config {
            plugins: PluginsConfig {
                safe_mode: true,
                allowlist: vec!["sample-dsp".to_owned()],
                output: Some("sample-out".to_owned()),
                settings,
            },
            playback: PlaybackConfig {
                replay_gain_album: true,
                ..PlaybackConfig::default()
            },
            ..Config::default()
        };

        let text = toml::to_string_pretty(&config).expect("serialise config");
        assert!(
            text.contains("[plugins.settings.sample-dsp]"),
            "settings table missing from serialised TOML:\n{text}"
        );
        let parsed: Config = toml::from_str(&text).expect("deserialise config");
        assert_eq!(parsed, config);
        assert_eq!(parsed.plugins.output.as_deref(), Some("sample-out"));
        assert!(parsed.playback.replay_gain_album);
    }

    #[test]
    fn plugins_section_deserialises_from_toml() {
        let parsed: Config = toml::from_str(
            r#"
            [plugins]
            safe_mode = true
            allowlist = ["sample-dsp"]
            output = "sample-out"

            [plugins.settings."sample-dsp"]
            enabled = "true"

            [playback]
            replay_gain_album = true
            "#,
        )
        .expect("deserialise config");

        assert!(parsed.plugins.safe_mode);
        assert_eq!(parsed.plugins.allowlist, ["sample-dsp"]);
        assert_eq!(parsed.plugins.output.as_deref(), Some("sample-out"));
        assert_eq!(
            parsed.plugins.settings.get("sample-dsp"),
            Some(&BTreeMap::from([("enabled".to_owned(), "true".to_owned())]))
        );
        assert!(parsed.playback.replay_gain_album);
    }

    #[test]
    fn defaults_are_sane() {
        let mut config = Config::default();
        assert_eq!(config.audio.volume, Volume::UNITY);
        assert_eq!(config.audio.pan, Pan::CENTER);
        assert_eq!(config.audio.buffer_ms, 0);
        assert!(config.playback.gapless);
        assert_eq!(config.playback.crossfade_ms, 0);
        assert_eq!(config.playback.speed, 1.0);
        assert_eq!(config.ui.scale, 1);
        assert_eq!(config.logging.level, "info");
        assert_eq!(config.validate(), Vec::<String>::new());
    }

    #[test]
    fn validation_resets_out_of_range_values_and_explains_why() {
        let mut config = Config {
            audio: AudioConfig {
                buffer_ms: 5_000,
                prebuffer_ms: 400,
                ..AudioConfig::default()
            },
            playback: PlaybackConfig {
                crossfade_ms: 60_000,
                ..PlaybackConfig::default()
            },
            ui: UiConfig {
                scale: 0,
                ..UiConfig::default()
            },
            logging: LoggingConfig {
                level: "verbose".to_owned(),
                ..LoggingConfig::default()
            },
            ..Config::default()
        };

        let warnings = config.validate();

        assert_eq!(warnings.len(), 4, "{warnings:?}");
        assert_eq!(config.audio.buffer_ms, AudioConfig::default().buffer_ms);
        assert_eq!(
            config.playback.crossfade_ms,
            PlaybackConfig::default().crossfade_ms
        );
        assert_eq!(config.ui.scale, UiConfig::default().scale);
        assert_eq!(config.logging.level, LoggingConfig::default().level);
        // A valid value in the same section must survive.
        assert_eq!(config.audio.prebuffer_ms, 400);
    }

    #[test]
    fn validation_clamps_out_of_range_speed() {
        let mut config = Config {
            playback: PlaybackConfig {
                speed: 3.0,
                ..PlaybackConfig::default()
            },
            ..Config::default()
        };
        let warnings = config.validate();
        assert_eq!(config.playback.speed, 2.0);
        assert_eq!(warnings.len(), 1, "{warnings:?}");

        let mut config = Config {
            playback: PlaybackConfig {
                speed: 0.25,
                ..PlaybackConfig::default()
            },
            ..Config::default()
        };
        config.validate();
        assert_eq!(config.playback.speed, 0.5);
    }

    #[test]
    fn validation_rejects_prebuffer_larger_than_buffer() {
        let mut config = Config {
            audio: AudioConfig {
                buffer_ms: 100,
                prebuffer_ms: 200,
                ..AudioConfig::default()
            },
            ..Config::default()
        };

        let warnings = config.validate();

        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(
            config.audio.prebuffer_ms,
            AudioConfig::default().prebuffer_ms
        );
        assert_eq!(config.audio.buffer_ms, 100);
    }

    #[test]
    fn validation_accepts_case_insensitive_log_levels() {
        let mut config = Config {
            logging: LoggingConfig {
                level: "DEBUG".to_owned(),
                ..LoggingConfig::default()
            },
            ..Config::default()
        };
        assert_eq!(config.validate(), Vec::<String>::new());
        assert_eq!(config.logging.level, "DEBUG");
    }
}
