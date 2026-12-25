//! The retained model the windows render, and the vocabulary of user intents.

use std::path::PathBuf;
use std::time::Duration;

use wa_dsp::{EqualizerSettings, SpectrumFrame};
use wa_player::PlayerStatus;

/// One row of the playlist window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistRow {
    /// Position in the playlist.
    pub index: usize,
    /// Title shown to the user.
    pub title: String,
    /// Track length, when known.
    pub length: Option<Duration>,
    /// Whether this row is the track that is playing.
    pub playing: bool,
}

/// Whether the time display shows elapsed or remaining time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TimeMode {
    /// Time played so far.
    #[default]
    Elapsed,
    /// Time left, shown with a leading minus sign.
    Remaining,
}

/// Everything the windows need to draw a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct UiModel {
    /// Latest player status.
    pub status: PlayerStatus,
    /// Playlist rows, in playlist order.
    pub playlist: Vec<PlaylistRow>,
    /// Selected playlist row.
    pub selected: Option<usize>,
    /// First visible playlist row.
    pub scroll: usize,
    /// Equalizer settings.
    pub eq: EqualizerSettings,
    /// Time display mode.
    pub time_mode: TimeMode,
    /// Horizontal scroll of the title marquee, in characters.
    pub title_scroll: usize,
    /// Visualisation band levels, each in `0.0..=1.0`.
    pub bands: Vec<f32>,
    /// The latest 576-bin spectrum and waveform frame from the
    /// analyser, for vis plugins.
    pub spectrum: SpectrumFrame,
}

impl UiModel {
    /// Creates a model showing `status` with empty playlist, equalizer and visualisation.
    #[must_use]
    pub fn new(status: PlayerStatus) -> Self {
        Self {
            status,
            playlist: Vec::new(),
            selected: None,
            scroll: 0,
            eq: EqualizerSettings::default(),
            time_mode: TimeMode::default(),
            title_scroll: 0,
            spectrum: SpectrumFrame {
                spectrum: [[0.0; 576]; 2],
                waveform: [[0.0; 576]; 2],
            },
            bands: Vec::new(),
        }
    }

    /// Returns the text of the time display.
    #[must_use]
    pub fn time_text(&self) -> String {
        let position = self.status.position;
        match (self.time_mode, self.status.duration) {
            (TimeMode::Remaining, Some(duration)) => {
                let remaining = duration.saturating_sub(position);
                format!("-{}", wa_core::time::format_mmss(remaining))
            }
            _ => wa_core::time::format_mmss(position),
        }
    }

    /// Returns the fraction of the track that has been played, or `None` when the
    /// duration is unknown.
    #[must_use]
    pub fn position_fraction(&self) -> Option<f32> {
        let duration = self.status.duration?;
        let total = duration.as_secs_f32();
        if total <= 0.0 {
            return None;
        }
        Some((self.status.position.as_secs_f32() / total).clamp(0.0, 1.0))
    }

    /// Returns the title shown in the marquee.
    #[must_use]
    pub fn title_text(&self) -> String {
        self.status
            .track_path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || "winamp-rs".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
    }
}

/// A transport button of the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransportButton {
    /// Previous track.
    Previous,
    /// Play.
    Play,
    /// Pause.
    Pause,
    /// Stop.
    Stop,
    /// Next track.
    Next,
    /// Open files.
    Eject,
}

/// A clickable or draggable part of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitTarget {
    /// The window title bar.
    TitleBar,
    /// The elapsed/remaining time display.
    TimeDisplay,
    /// The track title marquee.
    Title,
    /// The bitrate and sample-rate line.
    Info,
    /// The visualisation area.
    Visualizer,
    /// A transport button.
    Button(TransportButton),
    /// The playback position bar.
    PositionBar,
    /// The volume slider.
    VolumeSlider,
    /// The balance slider.
    PanSlider,
    /// The shuffle toggle.
    ShuffleToggle,
    /// The repeat toggle.
    RepeatToggle,
    /// The equalizer window toggle.
    EqualizerToggle,
    /// The playlist window toggle.
    PlaylistToggle,
    /// A playlist row.
    PlaylistRow(usize),
    /// The equalizer preamp slider.
    EqPreamp,
    /// One equalizer band slider.
    EqBand(usize),
}

/// A user intent the application turns into player requests.
#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    /// Start or resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Stop playback.
    Stop,
    /// Skip to the next track.
    Next,
    /// Skip to the previous track.
    Previous,
    /// Seek to a fraction of the current track.
    Seek(f32),
    /// Set the volume, `0.0..=1.0`.
    SetVolume(f32),
    /// Set the balance, `-1.0..=1.0`.
    SetPan(f32),
    /// Toggle shuffle.
    ToggleShuffle,
    /// Cycle the repeat mode.
    CycleRepeat,
    /// Play the playlist entry at an index.
    PlayIndex(usize),
    /// Select the playlist entry at an index without starting it.
    SelectIndex(usize),
    /// Remove the playlist entry at an index.
    RemoveIndex(usize),
    /// Set one equalizer band, in decibels.
    SetEqBand(usize, f32),
    /// Set the equalizer preamp, in decibels.
    SetEqPreamp(f32),
    /// Enable or disable the equalizer.
    ToggleEq,
    /// Switch between elapsed and remaining time.
    ToggleTimeMode,
    /// Add files to the playlist.
    AddPaths(Vec<PathBuf>),
    /// Scroll the playlist by a number of rows.
    Scroll(i32),
}
