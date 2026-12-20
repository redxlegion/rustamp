//! Typed configuration schema.

use serde::{Deserialize, Serialize};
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
    /// Apply replay gain when available.
    pub replay_gain: bool,
    /// Replay gain preamp in decibels.
    pub replay_gain_preamp_db: f32,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            gapless: true,
            crossfade_ms: 0,
            replay_gain: false,
            replay_gain_preamp_db: 0.0,
        }
    }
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
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            skin: "default".to_owned(),
            scale: 1,
            always_on_top: false,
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
    use super::{AudioConfig, Config, LoggingConfig, PlaybackConfig, UiConfig};
    use wa_core::{Pan, Volume};

    #[test]
    fn defaults_are_sane() {
        let mut config = Config::default();
        assert_eq!(config.audio.volume, Volume::UNITY);
        assert_eq!(config.audio.pan, Pan::CENTER);
        assert_eq!(config.audio.buffer_ms, 0);
        assert!(config.playback.gapless);
        assert_eq!(config.playback.crossfade_ms, 0);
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
