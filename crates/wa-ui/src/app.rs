//! Application state: player events in, user intents out.
//!
//! [`UiApp`] owns the retained [`UiModel`] the windows render, the shared equalizer
//! handle the audio path reads, and the visualisation analyser fed from the engine's
//! tap. It never blocks the audio path: every interaction is a non-blocking send or a
//! snapshot read, and the analyser runs on the caller's thread.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wa_skin::load_file;

use wa_audio::VisualizationTap;
use wa_core::{Pan, PlaybackState, PlayerCommand, PlayerEvent, Volume};
use wa_dsp::{EqualizerHandle, EqualizerSettings, SpectrumAnalyser, SpectrumFrame};
use wa_player::{Player, PlayerError, PlayerEventKind, PlayerRequest, PlayerStatus, RepeatMode};
use wa_playlist::Playlist;
use wa_plugin_host::{PluginVis, VisBuffer};

use crate::active::ActiveSkin;
use crate::error::UiError;
use crate::model::{FocusTarget, PlaylistRow, TimeMode, UiAction, UiModel, WindowKind};
use crate::windows::main::{focus_rect, main_action, main_layout};

/// The outcome of an asynchronous skin load requested with
/// [`UiApp::request_skin_load`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkinLoadEvent {
    /// The skin at `path` loaded successfully and is now active.
    Loaded {
        /// The skin file that was loaded.
        path: PathBuf,
    },
    /// Loading the skin at `path` failed; the current skin was kept.
    Failed {
        /// The skin file that was attempted.
        path: PathBuf,
        /// Why the load failed.
        error: String,
    },
}

/// A skin file loaded on a worker thread, handed back to the UI thread.
struct SkinLoadResult {
    path: PathBuf,
    skin: Result<wa_skin::Skin, String>,
}

/// Transform size of the analyser, in samples.
const FFT_SIZE: usize = 512;
/// Number of spectrum bands the visualisation draws: one per semitone.
const BAND_COUNT: usize = 75;
/// How far a band's held peak falls per poll, in normalised units.
///
/// The classic analyser holds each band's peak and lets it fall by three
/// sixteenths of a display row per frame.
const PEAK_DECAY: f32 = 3.0 / 240.0;
/// Characters per second the title marquee scrolls.
const MARQUEE_CHARS_PER_SECOND: f32 = 4.0;

/// Everything the UI needs to know about its preferences.
#[derive(Debug, Clone, PartialEq)]
pub struct UiSettings {
    /// Integer scale factor applied to the windows.
    pub scale: u32,
    /// Name of the active skin.
    pub skin: String,
    /// Keep the windows above other applications.
    pub always_on_top: bool,
    /// Equalizer settings applied on startup.
    pub eq: EqualizerSettings,
    /// Whether the system asks for reduced motion: the title marquee does not
    /// scroll and the visualiser bands stay still.
    pub reduced_motion: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            scale: 1,
            skin: "default".to_owned(),
            always_on_top: false,
            eq: EqualizerSettings::default(),
            reduced_motion: crate::reduced_motion(),
        }
    }
}

/// The UI application state.
impl std::fmt::Debug for UiApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiApp")
            .field("model", &self.model)
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// The UI application state: a player, its retained model and the shared audio settings.
pub struct UiApp {
    player: Player,
    settings: UiSettings,
    model: UiModel,
    /// Local mirror of the playlist, kept in sync with the player's playlist by this
    /// object's own actions.
    playlist: Playlist,
    eq_handle: EqualizerHandle,
    analyser: SpectrumAnalyser,
    /// Held band peaks, decaying toward the analyser's raw levels.
    peak_bands: Vec<f32>,
    tap: Option<VisualizationTap>,
    title_scroll_accum: f32,
    /// The skin currently drawn by the windows.
    active_skin: Arc<ActiveSkin>,
    /// Skins loaded on worker threads, for `poll_skin_loads`. A queue, so
    /// several in-flight loads each deliver their result in order.
    pending_skin: Arc<Mutex<Vec<SkinLoadResult>>>,
    /// The vis plugin to render the visualization window through,
    /// installed by the caller; `None` means the built-in bars.
    vis_plugin: RefCell<Option<PluginVis>>,
}

impl UiApp {
    /// Creates the application state for `player`, taking the
    /// visualisation tap. The DSP chain (gain, plugin DSP stages and
    /// the equalizer) is installed by the caller before this is
    /// called; `eq_handle` is the shared handle the equalizer stage
    /// reads from.
    pub fn new(player: Player, settings: UiSettings, eq_handle: EqualizerHandle) -> Self {
        let mut model = UiModel::new(player.status());
        model.bands = vec![0.0; BAND_COUNT];
        model.eq = settings.eq.clamped();
        let analyser = SpectrumAnalyser::new(FFT_SIZE, BAND_COUNT);

        let tap = player.visualization_consumer();

        Self {
            player,
            settings,
            model,
            playlist: Playlist::new(),
            eq_handle,
            vis_plugin: RefCell::new(None),
            analyser,
            peak_bands: vec![0.0; BAND_COUNT],
            tap,
            title_scroll_accum: 0.0,
            active_skin: Arc::new(ActiveSkin::builtin()),
            pending_skin: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Returns the skin the windows currently draw.
    #[must_use]
    pub fn active_skin(&self) -> Arc<ActiveSkin> {
        Arc::clone(&self.active_skin)
    }

    /// Replaces the active skin, e.g. after a synchronous initial load.
    pub fn set_active_skin(&mut self, skin: ActiveSkin) {
        self.active_skin = Arc::new(skin);
    }

    /// Stores a vis plugin for the visualization window to render
    /// through instead of the built-in bars.
    pub fn set_vis_plugin(&self, plugin: PluginVis) {
        *self.vis_plugin.borrow_mut() = Some(plugin);
    }

    /// Requests `path` be loaded on a worker thread. The result is picked
    /// up by [`Self::poll_skin_loads`]; playback is never interrupted.
    pub fn request_skin_load(&self, path: PathBuf) {
        let pending = Arc::clone(&self.pending_skin);
        std::thread::spawn(move || {
            let skin = load_file(&path).map_err(|err| err.to_string());
            if let Ok(mut queue) = pending.lock() {
                queue.push(SkinLoadResult { path, skin });
            }
        });
    }

    /// Applies any skin loads completed on worker threads, returning the
    /// events so the host can report failures. Loads apply in request
    /// order, so the last successful load wins; a failed load keeps the
    /// current skin.
    pub fn poll_skin_loads(&mut self) -> Vec<SkinLoadEvent> {
        let results = self
            .pending_skin
            .lock()
            .ok()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        let mut events = Vec::with_capacity(results.len());
        for result in results {
            match result.skin {
                Ok(skin) => {
                    self.active_skin = Arc::new(ActiveSkin::from_skin(skin));
                    events.push(SkinLoadEvent::Loaded { path: result.path });
                }
                Err(error) => events.push(SkinLoadEvent::Failed {
                    path: result.path,
                    error,
                }),
            }
        }
        events
    }

    /// Returns the retained model the windows render.
    #[must_use]
    pub fn model(&self) -> &UiModel {
        &self.model
    }

    /// Says which of the child windows are open.
    ///
    /// The main window lights its equalizer and playlist buttons while
    /// their windows are open, the way the original does.
    pub fn set_open_windows(&mut self, equalizer: bool, playlist: bool) {
        self.model.equalizer_open = equalizer;
        self.model.playlist_open = playlist;
    }

    /// Returns the latest status published by the player.
    #[must_use]
    pub fn player_status(&self) -> PlayerStatus {
        self.player.status()
    }

    /// Returns the equalizer handle shared with the audio path.
    #[must_use]
    pub fn equalizer_handle(&self) -> &EqualizerHandle {
        &self.eq_handle
    }

    /// Returns the UI settings.
    #[must_use]
    pub fn settings(&self) -> &UiSettings {
        &self.settings
    }

    /// Drains the player's event queue and re-syncs the model from the latest status.
    pub fn drain_events(&mut self) {
        while let Ok(event) = self.player.events().try_recv() {
            if let PlayerEventKind::Core(PlayerEvent::TrackStarted { .. }) = event {
                self.model.title_scroll = 0;
                self.title_scroll_accum = 0.0;
            }
        }
        self.sync_from_player();
    }

    /// Drains the visualisation tap into the analyser and updates the band levels.
    ///
    /// The classic analyser freezes on pause and drops to zero on stop, so
    /// the bands are only recomputed while playing; the tap is still drained
    /// so it does not back up.
    pub fn poll_visualization(&mut self) {
        let Some(tap) = self.tap.as_mut() else {
            return;
        };

        let channels = tap.channels();
        let mut samples = [0.0_f32; 1024];
        let mut total = 0;
        while total < samples.len() {
            let copied = tap.pop(&mut samples[total..]);
            if copied == 0 {
                break;
            }
            total += copied;
        }

        match self.model.status.state {
            PlaybackState::Stopped => {
                self.model.bands.fill(0.0);
                self.peak_bands.fill(0.0);
                return;
            }
            PlaybackState::Paused => return,
            PlaybackState::Playing => {}
        }
        if total == 0 {
            return;
        }
        if self.settings.reduced_motion {
            // The tap is drained, but the analyser keeps the bands and the
            // spectrum where they are.
            return;
        }

        self.analyser.push_interleaved(&samples[..total], channels);
        let mut raw = [0.0_f32; BAND_COUNT];
        self.analyser.bands(&mut raw);
        // Hold each band's peak and let it fall toward the raw level.
        for (peak, level) in self.peak_bands.iter_mut().zip(raw) {
            if level > *peak {
                *peak = level;
            } else {
                *peak = (*peak - PEAK_DECAY).max(0.0);
            }
        }
        self.model.bands.copy_from_slice(&self.peak_bands);
        if let Some(frame) = self.analyser.frame() {
            self.model.spectrum = frame;
        }
    }

    /// Renders `frame` through the installed vis plugin and returns
    /// the host-owned buffer it drew into, or `None` when no plugin
    /// is installed (the window then draws the built-in bars).
    pub fn render_vis_plugin(&self, frame: &SpectrumFrame) -> Option<VisBuffer> {
        let plugin = self.vis_plugin.borrow();
        let plugin = plugin.as_ref()?;
        plugin.render(&frame.spectrum, &frame.waveform);
        Some(plugin.buffer())
    }

    /// Advances the marquee and refreshes the model.
    pub fn tick(&mut self, dt: Duration) {
        self.sync_from_player();
        if self.settings.reduced_motion || self.model.status.state != PlaybackState::Playing {
            return;
        }

        self.title_scroll_accum += dt.as_secs_f32() * MARQUEE_CHARS_PER_SECOND;
        while self.title_scroll_accum >= 1.0 {
            self.model.title_scroll += 1;
            self.title_scroll_accum -= 1.0;
        }
    }

    /// Translates a user intent into player requests and updates the model.
    ///
    /// # Errors
    ///
    /// Returns an error when the player rejects a request or an intent is out of range.
    pub fn handle_action(&mut self, action: UiAction) -> Result<(), UiError> {
        match action {
            UiAction::Play
            | UiAction::Pause
            | UiAction::Stop
            | UiAction::Next
            | UiAction::Previous
            | UiAction::Seek(_)
            | UiAction::SetVolume(_)
            | UiAction::SetPan(_)
            | UiAction::ToggleShuffle
            | UiAction::CycleRepeat => self.handle_transport(action),
            UiAction::PlayIndex(_)
            | UiAction::SelectIndex(_)
            | UiAction::RemoveIndex(_)
            | UiAction::RemoveSelected
            | UiAction::RemoveAll
            | UiAction::SelectAll
            | UiAction::SelectNone
            | UiAction::InvertSelection
            | UiAction::SortPlaylist
            | UiAction::AddPaths(_)
            | UiAction::Scroll(_) => self.handle_playlist(action),
            UiAction::SetEqBand(_, _) | UiAction::SetEqPreamp(_) | UiAction::ToggleEq => {
                self.handle_eq(action)
            }
            UiAction::SetTimeMode(mode) => {
                self.model.time_mode = mode;
                Ok(())
            }
            UiAction::ToggleTimeMode => {
                self.model.time_mode = match self.model.time_mode {
                    TimeMode::Elapsed => TimeMode::Remaining,
                    TimeMode::Remaining => TimeMode::Elapsed,
                };
                Ok(())
            }
            UiAction::FocusNext => {
                self.model.focus = Some(match self.model.focus {
                    Some(target) => target.next(),
                    None => FocusTarget::ALL[0],
                });
                Ok(())
            }
            UiAction::FocusPrevious => {
                self.model.focus = Some(match self.model.focus {
                    Some(target) => target.previous(),
                    None => FocusTarget::ALL[FocusTarget::ALL.len() - 1],
                });
                Ok(())
            }
            UiAction::ActivateFocus => {
                let Some(action) = self.focus_activation() else {
                    return Ok(());
                };
                if let UiAction::ToggleWindow(kind) = action {
                    return Err(window_hand_off(kind));
                }
                self.handle_action(action)
            }
            UiAction::ToggleWindow(kind) => Err(window_hand_off(kind)),
            UiAction::OpenFiles => Err(UiError::HostAction(
                "the host opens the file dialog".to_owned(),
            )),
        }
    }

    /// Returns the action activating the focused widget produces, if the widget
    /// has one.
    ///
    /// The activation is the action a mouse click on the widget produces. A
    /// click on a slider takes the value at the centre of the control, so the
    /// activation of the position bar seeks to the middle of the track, the
    /// activation of the volume slider sets the volume to half and the
    /// activation of the balance slider centres the balance. The arrow keys
    /// remain the fine-grained control.
    ///
    /// The window buttons open their window, which the host owns; the
    /// application reports that intent as [`UiAction::ToggleWindow`].
    #[must_use]
    pub fn focus_activation(&self) -> Option<UiAction> {
        let target = self.model.focus?;
        match target {
            FocusTarget::Equalizer => Some(UiAction::ToggleWindow(WindowKind::Equalizer)),
            FocusTarget::Playlist => Some(UiAction::ToggleWindow(WindowKind::Playlist)),
            _ => {
                let skin = self.active_skin.palette;
                let layout = main_layout(skin);
                let rect = focus_rect(target, &layout)?;
                let x = rect.x + rect.width / 2;
                main_action(target.hit_target(), x, skin)
            }
        }
    }

    #[allow(clippy::needless_pass_by_value)]
    fn handle_transport(&mut self, action: UiAction) -> Result<(), UiError> {
        match action {
            UiAction::Play => self
                .player
                .command(PlayerCommand::Play)
                .map_err(player_error)?,
            UiAction::Pause => self
                .player
                .command(PlayerCommand::Pause)
                .map_err(player_error)?,
            UiAction::Stop => self
                .player
                .command(PlayerCommand::Stop)
                .map_err(player_error)?,
            UiAction::Next => self
                .player
                .command(PlayerCommand::Next)
                .map_err(player_error)?,
            UiAction::Previous => self
                .player
                .command(PlayerCommand::Previous)
                .map_err(player_error)?,
            UiAction::Seek(fraction) => {
                let Some(duration) = self.player.status().duration else {
                    return Ok(());
                };
                let position =
                    Duration::from_secs_f32(duration.as_secs_f32() * fraction.clamp(0.0, 1.0));
                self.player
                    .command(PlayerCommand::Seek { position })
                    .map_err(player_error)?;
            }
            UiAction::SetVolume(volume) => {
                self.player
                    .command(PlayerCommand::SetVolume {
                        volume: Volume::new(volume),
                    })
                    .map_err(player_error)?;
            }
            UiAction::SetPan(pan) => {
                self.player
                    .command(PlayerCommand::SetPan { pan: Pan::new(pan) })
                    .map_err(player_error)?;
            }
            UiAction::ToggleShuffle => {
                let enabled = !self.player.status().shuffle;
                self.player
                    .send(PlayerRequest::SetShuffle { enabled })
                    .map_err(player_error)?;
            }
            UiAction::CycleRepeat => {
                let next = match self.player.status().repeat {
                    RepeatMode::Off => RepeatMode::All,
                    RepeatMode::All => RepeatMode::One,
                    RepeatMode::One => RepeatMode::Off,
                };
                self.player
                    .send(PlayerRequest::SetRepeat { mode: next })
                    .map_err(player_error)?;
            }
            _ => unreachable!("handle_transport only receives transport actions"),
        }
        Ok(())
    }

    #[allow(clippy::needless_pass_by_value)]
    fn handle_playlist(&mut self, action: UiAction) -> Result<(), UiError> {
        match action {
            UiAction::SelectIndex(index) => {
                if index < self.playlist.len() {
                    self.model.selected = vec![index];
                }
            }
            UiAction::PlayIndex(index) => {
                self.player
                    .send(PlayerRequest::PlayIndex { index })
                    .map_err(player_error)?;
            }
            UiAction::RemoveIndex(index) => {
                self.player
                    .send(PlayerRequest::RemoveTrack { index })
                    .map_err(player_error)?;
                let _ = self.playlist.remove(index);
                self.sync_from_player();
            }
            UiAction::RemoveSelected => {
                // The selected entries go last first, so the indices of the
                // ones before them stay valid.
                let mut selected = self.model.selected.clone();
                selected.sort_unstable();
                selected.reverse();
                for index in selected {
                    if index < self.playlist.len() {
                        self.player
                            .send(PlayerRequest::RemoveTrack { index })
                            .map_err(player_error)?;
                        let _ = self.playlist.remove(index);
                    }
                }
                self.model.selected.clear();
                self.sync_from_player();
            }
            UiAction::RemoveAll => {
                self.player
                    .send(PlayerRequest::ClearPlaylist)
                    .map_err(player_error)?;
                self.playlist.clear();
                self.model.selected.clear();
                self.model.scroll = 0;
                self.sync_from_player();
            }
            UiAction::SelectAll => {
                self.model.selected = (0..self.playlist.len()).collect();
            }
            UiAction::SelectNone => {
                self.model.selected.clear();
            }
            UiAction::InvertSelection => {
                let selected = self.model.selected.clone();
                self.model.selected = (0..self.playlist.len())
                    .filter(|index| !selected.contains(index))
                    .collect();
            }
            UiAction::SortPlaylist => {
                self.playlist.sort_by(wa_playlist::SortKey::Title);
                self.sync_from_player();
            }
            UiAction::AddPaths(paths) => {
                self.player
                    .send(PlayerRequest::AddTracks {
                        paths: paths.clone(),
                    })
                    .map_err(player_error)?;
                for path in &paths {
                    self.playlist.push(path);
                }
                self.sync_from_player();
            }
            UiAction::Scroll(delta) => {
                if delta >= 0 {
                    self.model.scroll = self
                        .model
                        .scroll
                        .saturating_add(usize::try_from(delta.unsigned_abs()).unwrap_or(0));
                } else {
                    self.model.scroll = self
                        .model
                        .scroll
                        .saturating_sub(usize::try_from(delta.unsigned_abs()).unwrap_or(0));
                }
                let max = self.playlist.len().saturating_sub(1);
                if self.model.scroll > max {
                    self.model.scroll = max;
                }
            }
            _ => unreachable!("handle_playlist only receives playlist actions"),
        }
        Ok(())
    }

    #[allow(clippy::needless_pass_by_value)]
    fn handle_eq(&mut self, action: UiAction) -> Result<(), UiError> {
        match action {
            UiAction::SetEqBand(index, db) => {
                if index >= 10 {
                    return Err(UiError::Player(format!(
                        "equalizer band {index} is out of range"
                    )));
                }
                let mut settings = self.eq_handle.settings();
                settings.bands_db[index] = db.clamp(-wa_dsp::EQ_MAX_DB, wa_dsp::EQ_MAX_DB);
                settings.enabled = true;
                self.eq_handle.set(settings);
                self.model.eq = settings;
            }
            UiAction::SetEqPreamp(db) => {
                let mut settings = self.eq_handle.settings();
                settings.preamp_db = db.clamp(-wa_dsp::EQ_MAX_DB, wa_dsp::EQ_MAX_DB);
                settings.enabled = true;
                self.eq_handle.set(settings);
                self.model.eq = settings;
            }
            UiAction::ToggleEq => {
                let mut settings = self.eq_handle.settings();
                settings.enabled = !settings.enabled;
                self.eq_handle.set(settings);
                self.model.eq = settings;
            }
            _ => unreachable!("handle_eq only receives equalizer actions"),
        }
        Ok(())
    }

    /// Re-reads the player status and rebuilds the playlist rows from the local mirror.
    fn sync_from_player(&mut self) {
        let status = self.player.status();
        self.model.status = status.clone();
        self.model.playlist = self
            .playlist
            .iter()
            .enumerate()
            .map(|(index, entry)| PlaylistRow {
                index,
                title: entry
                    .title
                    .clone()
                    .unwrap_or_else(|| file_name(&entry.path)),
                length: entry.length_ms.map(Duration::from_millis),
                playing: status.current_index == Some(index),
            })
            .collect();

        let max = self.model.playlist.len().saturating_sub(1);
        if self.model.scroll > max {
            self.model.scroll = max;
        }
    }
}

impl Drop for UiApp {
    fn drop(&mut self) {
        // The vis plugin's `destroy` runs plugin code from its
        // library, so it must run while the library is still loaded:
        // the player (and the `PluginHost` behind its opener) drops
        // only after this body runs.
        self.vis_plugin.borrow_mut().take();
    }
}

/// Converts a player error into a [`UiError`].
///
/// `PlayerError` is a plain enum, so moving it costs nothing.
#[allow(clippy::needless_pass_by_value)]
fn player_error(err: PlayerError) -> UiError {
    UiError::Player(err.to_string())
}

/// The error the application reports when it is asked to open a window.
///
/// Opening a window is the host's work, so the application hands the action
/// over and says which window it is about.
fn window_hand_off(kind: WindowKind) -> UiError {
    UiError::HostAction(format!("the host opens the {} window", kind.name()))
}

/// Returns the file name of `path`, falling back to the full path.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}
