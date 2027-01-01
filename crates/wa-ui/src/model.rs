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
    /// The selected playlist rows.
    pub selected: Vec<usize>,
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
    /// The focused widget of the main window, when one has the focus.
    pub focus: Option<FocusTarget>,
    /// Whether the equalizer window is open.
    ///
    /// The main window lights its equalizer button while the window is
    /// open, the way the original does.
    pub equalizer_open: bool,
    /// Whether the playlist window is open.
    pub playlist_open: bool,
}

impl UiModel {
    /// Creates a model showing `status` with empty playlist, equalizer and visualisation.
    #[must_use]
    pub fn new(status: PlayerStatus) -> Self {
        Self {
            status,
            playlist: Vec::new(),
            selected: Vec::new(),
            scroll: 0,
            eq: EqualizerSettings::default(),
            time_mode: TimeMode::default(),
            title_scroll: 0,
            spectrum: SpectrumFrame {
                spectrum: [[0.0; 576]; 2],
                waveform: [[0.0; 576]; 2],
            },
            bands: Vec::new(),
            focus: None,
            equalizer_open: false,
            playlist_open: false,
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
                || "rustamp".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
    }
}

/// One of the four classic windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    /// Main player window.
    Main,
    /// Equalizer window.
    Equalizer,
    /// Playlist window.
    Playlist,
    /// Visualisation window.
    Visualization,
}

impl WindowKind {
    /// The window's name, as it appears in messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Equalizer => "equalizer",
            Self::Playlist => "playlist",
            Self::Visualization => "visualisation",
        }
    }

    /// The window with the name `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "main" => Some(Self::Main),
            "equalizer" => Some(Self::Equalizer),
            "playlist" => Some(Self::Playlist),
            "visualisation" => Some(Self::Visualization),
            _ => None,
        }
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
    /// The menu button in the title bar's top-left corner.
    MenuButton,
    /// The minimize button in the title bar's top-right corner.
    MinimizeButton,
    /// The shade button in the title bar's top-right corner.
    ShadeButton,
    /// The close button in the title bar's top-right corner.
    CloseButton,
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
    /// The equalizer's on button.
    EqOn,
    /// The equalizer's auto button.
    EqAuto,
    /// One of the playlist window's buttons.
    PlaylistButton(PlaylistButton),
}

/// The playlist window's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaylistButton {
    /// Adds files, folders or addresses to the playlist.
    Add,
    /// Removes entries from the playlist.
    Remove,
    /// Selects entries.
    Select,
    /// The other commands.
    Misc,
    /// Saves and loads the playlist.
    List,
}

impl PlaylistButton {
    /// The name the button carries, the way the classic labels it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Add => "ADD",
            Self::Remove => "REM",
            Self::Select => "SEL",
            Self::Misc => "MISC",
            Self::List => "LIST",
        }
    }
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
    /// Remove the selected playlist entries.
    RemoveSelected,
    /// Remove every playlist entry.
    RemoveAll,
    /// Select every playlist entry.
    SelectAll,
    /// Select no playlist entry.
    SelectNone,
    /// Invert the playlist's selection.
    InvertSelection,
    /// Sort the playlist by title.
    SortPlaylist,
    /// Set one equalizer band, in decibels.
    SetEqBand(usize, f32),
    /// Set the equalizer preamp, in decibels.
    SetEqPreamp(f32),
    /// Enable or disable the equalizer.
    ToggleEq,
    /// Switch between elapsed and remaining time.
    ToggleTimeMode,
    /// Show the elapsed or the remaining time.
    SetTimeMode(TimeMode),
    /// Add files to the playlist.
    AddPaths(Vec<PathBuf>),
    /// Scroll the playlist by a number of rows.
    Scroll(i32),
    /// Move the focus to the next focusable widget.
    FocusNext,
    /// Move the focus to the previous focusable widget.
    FocusPrevious,
    /// Activate the focused widget.
    ActivateFocus,
    /// Show or hide a window of the application.
    ///
    /// The host owns the windows, so the application reports the intent and
    /// the host carries it out.
    ToggleWindow(WindowKind),
    /// Open the file dialog and add the chosen files to the playlist.
    ///
    /// The host owns the dialog, so the application reports the intent and
    /// the host carries it out.
    OpenFiles,
}

/// A focusable widget of the main window.
///
/// The variants are in the classic layout order: the transport buttons, the
/// position bar, the volume and balance sliders, the shuffle and repeat
/// toggles and the two window buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusTarget {
    /// The previous-track button.
    Previous,
    /// The play button.
    Play,
    /// The pause button.
    Pause,
    /// The stop button.
    Stop,
    /// The next-track button.
    Next,
    /// The playback position bar.
    PositionBar,
    /// The volume slider.
    Volume,
    /// The balance slider.
    Balance,
    /// The shuffle toggle.
    Shuffle,
    /// The repeat toggle.
    Repeat,
    /// The button that opens the equalizer window.
    Equalizer,
    /// The button that opens the playlist window.
    Playlist,
}

impl FocusTarget {
    /// Every focusable widget, in the classic layout order.
    pub const ALL: &'static [Self] = &[
        Self::Previous,
        Self::Play,
        Self::Pause,
        Self::Stop,
        Self::Next,
        Self::PositionBar,
        Self::Volume,
        Self::Balance,
        Self::Shuffle,
        Self::Repeat,
        Self::Equalizer,
        Self::Playlist,
    ];

    /// Returns the widget after this one, wrapping around at the end.
    #[must_use]
    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    /// Returns the widget before this one, wrapping around at the start.
    #[must_use]
    pub fn previous(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// The part of the main window this widget is.
    #[must_use]
    pub fn hit_target(self) -> HitTarget {
        match self {
            Self::Previous => HitTarget::Button(TransportButton::Previous),
            Self::Play => HitTarget::Button(TransportButton::Play),
            Self::Pause => HitTarget::Button(TransportButton::Pause),
            Self::Stop => HitTarget::Button(TransportButton::Stop),
            Self::Next => HitTarget::Button(TransportButton::Next),
            Self::PositionBar => HitTarget::PositionBar,
            Self::Volume => HitTarget::VolumeSlider,
            Self::Balance => HitTarget::PanSlider,
            Self::Shuffle => HitTarget::ShuffleToggle,
            Self::Repeat => HitTarget::RepeatToggle,
            Self::Equalizer => HitTarget::EqualizerToggle,
            Self::Playlist => HitTarget::PlaylistToggle,
        }
    }

    /// The position of this widget in the focus order.
    fn index(self) -> usize {
        match self {
            Self::Previous => 0,
            Self::Play => 1,
            Self::Pause => 2,
            Self::Stop => 3,
            Self::Next => 4,
            Self::PositionBar => 5,
            Self::Volume => 6,
            Self::Balance => 7,
            Self::Shuffle => 8,
            Self::Repeat => 9,
            Self::Equalizer => 10,
            Self::Playlist => 11,
        }
    }
}
