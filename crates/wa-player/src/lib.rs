//! Player core: transport state machine, playlist integration and event forwarding.
//!
//! The player owns a coordinator thread that drives the audio engine, keeps the playlist
//! and publishes state. Callers (a user interface, the command line, a plugin host) send
//! [`PlayerRequest`]s and observe [`PlayerEventKind`]s and [`PlayerStatus`]; none of them
//! ever touch the audio path directly.

#![forbid(unsafe_code)]

mod replay_gain;

pub use replay_gain::resolve_gain;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};
use thiserror::Error;
use wa_audio::{AudioError, Engine, EngineConfig, EngineEvent, OutputSink, VisualizationTap};
use wa_codec::{CodecError, Decoder};
use wa_core::time::{duration_to_frames, frames_to_duration};
use wa_core::{
    AudioProcessor, Pan, PlaybackState, PlayerCommand, PlayerEvent, StreamFormat, TrackId, Volume,
};
use wa_dsp::{GainStageHandle, Loudness, loudness};
use wa_metadata::{read_properties, read_tags};
use wa_playlist::{Playlist, PlaylistError};

/// How playback repeats once the playlist is exhausted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RepeatMode {
    /// Stop at the end of the playlist.
    #[default]
    Off,
    /// Play the current track again.
    One,
    /// Start over from the first track.
    All,
}

/// How often the coordinator refreshes the published status.
const STATUS_INTERVAL: Duration = Duration::from_millis(50);

/// Minimum spacing between published position events.
const POSITION_EVENT_INTERVAL: Duration = Duration::from_millis(250);

/// Failure of a player operation.
#[derive(Debug, Error)]
pub enum PlayerError {
    /// The audio engine failed.
    #[error(transparent)]
    Audio(#[from] AudioError),

    /// A playlist operation failed.
    #[error(transparent)]
    Playlist(#[from] PlaylistError),

    /// The player has stopped.
    #[error("the player has stopped")]
    Stopped,

    /// The coordinator thread could not be started or joined.
    #[error("player thread failure: {0}")]
    Thread(String),

    /// An argument to a player call was invalid.
    #[error("invalid player argument: {0}")]
    InvalidArgument(String),
}

/// Opens a file into a decoder.
///
/// The player asks its opener for every track it starts, so a host can
/// route files to plugin input decoders before falling back to the
/// built-in decoder.
pub trait DecoderOpener: Send + Sync {
    /// Opens `path` and returns a decoder for it.
    ///
    /// # Errors
    ///
    /// Returns an error when no decoder can open the file.
    fn open(&self, path: &Path) -> Result<Box<dyn Decoder>, CodecError>;
}

/// Opens files with the built-in symphonia decoder.
#[derive(Debug, Default)]
pub struct SymphoniaOpener;

impl DecoderOpener for SymphoniaOpener {
    fn open(&self, path: &Path) -> Result<Box<dyn Decoder>, CodecError> {
        match path.to_str().and_then(stream_url) {
            Some(url) => wa_codec::open_url(url),
            None => wa_codec::open(path),
        }
    }
}

/// The HTTP URL `path` names, if it names one.
///
/// The player carries URLs as paths, so a track added as `http://host/file.mp3`
/// reaches the opener as a path with that text.
fn stream_url(path: &str) -> Option<&str> {
    if path.starts_with("http://") || path.starts_with("https://") {
        return Some(path);
    }
    None
}

/// Replay-gain settings for a player: whether replay gain is applied,
/// whether album gain is used when a track has no gain tag, and the
/// preamp in decibels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplayGainSettings {
    /// Apply replay gain to each track.
    pub enabled: bool,
    /// Use album gain when a track has no track gain tag.
    pub album: bool,
    /// Preamp in decibels, applied on top of the resolved gain.
    pub preamp_db: f32,
}

/// A request for the player.
pub enum PlayerRequest {
    /// A transport or output command.
    Command(PlayerCommand),
    /// Append tracks to the playlist.
    AddTracks {
        /// Files to append.
        paths: Vec<PathBuf>,
    },
    /// Replace the playlist with the contents of a playlist file.
    LoadPlaylist {
        /// Playlist file to read.
        path: PathBuf,
    },
    /// Write the current playlist to a file.
    SavePlaylist {
        /// Playlist file to write.
        path: PathBuf,
    },
    /// Remove every track.
    ClearPlaylist,
    /// Start the playlist entry at `index`.
    PlayIndex {
        /// Position in the playlist.
        index: usize,
    },
    /// Remove the playlist entry at `index`.
    RemoveTrack {
        /// Position in the playlist.
        index: usize,
    },
    /// Append a track to the play queue, which plays before the rest of the playlist.
    Enqueue {
        /// File to queue.
        path: PathBuf,
    },
    /// Empty the play queue.
    ClearQueue,
    /// Set the repeat mode.
    SetRepeat {
        /// Requested mode.
        mode: RepeatMode,
    },
    /// Enable or disable shuffle.
    SetShuffle {
        /// Whether shuffle is on.
        enabled: bool,
    },
    /// Install or remove the audio processor.
    SetProcessor {
        /// The processor, or `None` to remove it.
        processor: Option<Box<dyn AudioProcessor>>,
    },
    /// Hand the visualisation tap to the caller.
    TakeVisualization {
        /// Channel that receives the tap, or `None` when it was already taken.
        reply: Sender<Option<VisualizationTap>>,
    },
    /// Set the playback speed, 0.5×–2.0×.
    SetSpeed {
        /// Requested speed.
        speed: f32,
    },
    /// Stop the player and release the audio device.
    Shutdown,
}

impl std::fmt::Debug for PlayerRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Command(command) => f.debug_tuple("Command").field(command).finish(),
            Self::AddTracks { paths } => f.debug_struct("AddTracks").field("paths", paths).finish(),
            Self::LoadPlaylist { path } => {
                f.debug_struct("LoadPlaylist").field("path", path).finish()
            }
            Self::SavePlaylist { path } => {
                f.debug_struct("SavePlaylist").field("path", path).finish()
            }
            Self::ClearPlaylist => f.write_str("ClearPlaylist"),
            Self::PlayIndex { index } => f.debug_struct("PlayIndex").field("index", index).finish(),
            Self::RemoveTrack { index } => {
                f.debug_struct("RemoveTrack").field("index", index).finish()
            }
            Self::Enqueue { path } => f.debug_struct("Enqueue").field("path", path).finish(),
            Self::ClearQueue => f.write_str("ClearQueue"),
            Self::SetRepeat { mode } => f.debug_struct("SetRepeat").field("mode", mode).finish(),
            Self::SetShuffle { enabled } => f
                .debug_struct("SetShuffle")
                .field("enabled", enabled)
                .finish(),
            Self::SetProcessor { .. } => f.write_str("SetProcessor"),
            Self::TakeVisualization { .. } => f.write_str("TakeVisualization"),
            Self::SetSpeed { speed } => f.debug_struct("SetSpeed").field("speed", speed).finish(),
            Self::Shutdown => f.write_str("Shutdown"),
        }
    }
}

/// An event published by the player.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEventKind {
    /// A playback event from the core vocabulary.
    Core(PlayerEvent),
    /// The playlist contents changed.
    PlaylistChanged {
        /// Number of entries after the change.
        length: usize,
    },
    /// The play queue changed.
    QueueChanged {
        /// Number of queued tracks.
        length: usize,
    },
    /// Repeat or shuffle changed.
    ModeChanged {
        /// Current repeat mode.
        repeat: RepeatMode,
        /// Whether shuffle is on.
        shuffle: bool,
    },
    /// The player stopped and will accept no further requests.
    Stopped,
}

/// A snapshot of the player state.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerStatus {
    /// Transport state.
    pub state: PlaybackState,
    /// Position within the current track.
    pub position: Duration,
    /// Duration of the current track, when known.
    pub duration: Option<Duration>,
    /// Identifier of the current track.
    pub track: Option<TrackId>,
    /// Path of the current track.
    pub track_path: Option<PathBuf>,
    /// Index of the current track.
    pub current_index: Option<usize>,
    /// Number of playlist entries.
    pub playlist_length: usize,
    /// Number of tracks waiting in the play queue.
    pub queue_length: usize,
    /// Current repeat mode.
    pub repeat: RepeatMode,
    /// Whether shuffle is enabled.
    pub shuffle: bool,
    /// Output volume.
    pub volume: Volume,
    /// Stereo balance.
    pub pan: Pan,
    /// Format the output device plays.
    pub output: StreamFormat,
    /// Description of the output backend.
    pub output_description: String,
    /// Sample rate of the track that plays, in hertz.
    ///
    /// The windows show it the way the original does, next to the
    /// bitrate.
    pub track_rate: u32,
    /// Bitrate of the track that plays, in bits per second.
    ///
    /// `None` when the container does not declare one.
    pub bitrate: Option<u32>,
}

/// The bitrate of the track at `path`, in bits per second.
///
/// The container knows the bitrate of most tracks; a track that does not
/// declare one has none to show.
fn read_bitrate(path: &Path) -> Option<u32> {
    let properties = read_properties(path).ok()?;
    properties.bitrate.map(|kbps| kbps.saturating_mul(1000))
}

/// Handle to a running player.
pub struct Player {
    requests: Sender<PlayerRequest>,
    events: Receiver<PlayerEventKind>,
    status: Arc<Mutex<PlayerStatus>>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl Player {
    /// Starts a player that plays through `sink` in `output` format.
    ///
    /// `opener` opens every track the player starts; `replay_gain`
    /// configures per-track gain application and `gain` is the handle
    /// the player writes the resolved gain to. `speed` is the initial
    /// playback speed, 0.5×–2.0×; `crossfade_ms` is the crossfade window
    /// in milliseconds (0 disables crossfading).
    ///
    /// # Errors
    ///
    /// Returns an error when `speed` is outside 0.5×–2.0×, when the audio
    /// engine cannot start or the coordinator thread cannot be spawned.
    pub fn start(
        sink: Box<dyn OutputSink>,
        output: StreamFormat,
        opener: Arc<dyn DecoderOpener>,
        replay_gain: ReplayGainSettings,
        gain: GainStageHandle,
        speed: f32,
        crossfade_ms: u32,
    ) -> Result<Self, PlayerError> {
        if !(0.5..=2.0).contains(&speed) {
            return Err(PlayerError::InvalidArgument(format!(
                "speed {speed} is outside the supported range 0.5..=2.0"
            )));
        }
        let (requests, request_rx) = bounded::<PlayerRequest>(64);
        let (event_tx, events) = bounded::<PlayerEventKind>(512);
        let status = Arc::new(Mutex::new(PlayerStatus {
            state: PlaybackState::Stopped,
            position: Duration::ZERO,
            duration: None,
            track: None,
            track_path: None,
            current_index: None,
            playlist_length: 0,
            queue_length: 0,
            repeat: RepeatMode::Off,
            shuffle: false,
            volume: Volume::UNITY,
            pan: Pan::CENTER,
            output,
            output_description: String::new(),
            track_rate: output.sample_rate(),
            bitrate: None,
        }));

        let thread_status = Arc::clone(&status);
        let thread = std::thread::Builder::new()
            .name("wa-player".to_owned())
            .spawn(move || {
                coordinate(
                    sink,
                    output,
                    CoordinatorSetup {
                        opener,
                        replay_gain,
                        gain,
                        speed,
                        crossfade_ms,
                    },
                    &request_rx,
                    event_tx,
                    thread_status,
                );
            })
            .map_err(|err| PlayerError::Thread(err.to_string()))?;

        Ok(Self {
            requests,
            events,
            status,
            thread: Some(thread),
        })
    }

    /// Sends a request.
    ///
    /// # Errors
    ///
    /// Returns an error when the player has stopped.
    pub fn send(&self, request: PlayerRequest) -> Result<(), PlayerError> {
        self.requests
            .send(request)
            .map_err(|_| PlayerError::Stopped)
    }

    /// Sends a transport command.
    ///
    /// # Errors
    ///
    /// Returns an error when the player has stopped.
    pub fn command(&self, command: PlayerCommand) -> Result<(), PlayerError> {
        self.send(PlayerRequest::Command(command))
    }

    /// Sets the playback speed, 0.5×–2.0×.
    ///
    /// A playing track is re-opened at its current source position at the
    /// new speed. Live streams (no known length) ignore the change.
    ///
    /// # Errors
    ///
    /// Returns an error when `speed` is outside 0.5×–2.0× or when the
    /// player has stopped.
    pub fn set_speed(&self, speed: f32) -> Result<(), PlayerError> {
        if !(0.5..=2.0).contains(&speed) {
            return Err(PlayerError::InvalidArgument(format!(
                "speed {speed} is outside the supported range 0.5..=2.0"
            )));
        }
        self.send(PlayerRequest::SetSpeed { speed })
    }

    /// Installs or removes the audio processor.
    ///
    /// # Errors
    ///
    /// Returns an error when the player has stopped.
    pub fn set_processor(
        &self,
        processor: Option<Box<dyn AudioProcessor>>,
    ) -> Result<(), PlayerError> {
        self.send(PlayerRequest::SetProcessor { processor })
    }

    /// Takes the visualisation tap, or returns `None` when it was already taken.
    pub fn visualization_consumer(&self) -> Option<VisualizationTap> {
        let (reply, response) = bounded(1);
        self.send(PlayerRequest::TakeVisualization { reply }).ok()?;
        response.recv_timeout(Duration::from_secs(1)).ok().flatten()
    }

    /// Receiver for player events.
    pub fn events(&self) -> &Receiver<PlayerEventKind> {
        &self.events
    }

    /// Returns a sender that other threads can use to drive the player.
    pub fn sender(&self) -> Sender<PlayerRequest> {
        self.requests.clone()
    }

    /// Returns the latest published status.
    pub fn status(&self) -> PlayerStatus {
        self.status
            .lock()
            .expect("player status mutex poisoned")
            .clone()
    }

    /// Stops the player and releases the audio device.
    ///
    /// # Errors
    ///
    /// Returns an error when the coordinator thread could not be joined.
    pub fn shutdown(mut self) -> Result<(), PlayerError> {
        self.stop_thread()
    }

    fn stop_thread(&mut self) -> Result<(), PlayerError> {
        let _ = self.requests.send(PlayerRequest::Shutdown);
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| PlayerError::Thread("the coordinator thread panicked".to_owned()))?;
        }
        Ok(())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.stop_thread();
    }
}

/// State owned by the coordinator thread.
struct Coordinator {
    engine: Engine,
    // Declared after `engine` on purpose: field drop order destroys
    // the engine (and its DSP chain) before the opener, so the
    // `PluginHost` behind a plugin opener outlives every adapter
    // built from it.
    opener: Arc<dyn DecoderOpener>,
    /// Replay-gain settings for the tracks this coordinator starts;
    /// applied per track in `start_source`.
    replay_gain: ReplayGainSettings,
    /// Handle the player writes the resolved per-track gain to.
    gain: GainStageHandle,
    /// Loudness scans, cached by `(path, size, mtime)`.
    loudness_cache: HashMap<(PathBuf, u64, SystemTime), Loudness>,
    /// Playback speed applied to every track the coordinator starts.
    speed: f32,
    /// Crossfade window in output frames; `0` disables crossfading.
    fade_frames: usize,
    /// Sample rate of the output stream.
    output_rate: u32,
    /// Whether the current track has already been faded into.
    fade_issued: bool,
    /// The track a pending crossfade will promote, when one is in flight.
    fade_target: Option<FadeTarget>,
    playlist: Playlist,
    queue: VecDeque<PathBuf>,
    ids: wa_core::IdGen,
    /// Index of the playing track within the playlist; `None` for queued tracks.
    current: Option<usize>,
    /// Identifier of the playing track, whatever its origin.
    current_id: Option<TrackId>,
    /// Path of the playing track.
    current_path: Option<PathBuf>,
    state: PlaybackState,
    repeat: RepeatMode,
    shuffle: bool,
    random_state: u64,
    volume: Volume,
    pan: Pan,
    current_rate: u32,
    /// The bitrate of the track that plays, in bits per second.
    current_bitrate: Option<u32>,
    duration_frames: Option<u64>,
    last_position_event: Duration,
    events: Sender<PlayerEventKind>,
    status: Arc<Mutex<PlayerStatus>>,
}

impl Coordinator {
    fn emit(&self, event: PlayerEventKind) {
        // Consumers react to an event by reading the status snapshot, so the snapshot
        // must already reflect whatever the event describes.
        self.publish();
        let _ = self.events.try_send(event);
    }

    fn emit_core(&self, event: PlayerEvent) {
        self.emit(PlayerEventKind::Core(event));
    }

    fn set_state(&mut self, state: PlaybackState) {
        if self.state != state {
            self.state = state;
            self.emit_core(PlayerEvent::StateChanged { state });
        }
    }

    /// Reports a failure and always announces that playback stopped.
    ///
    /// The state notification is emitted even when the player was already stopped, so a
    /// front end that waits for "stopped" can never hang after a failed start.
    fn fail(&mut self, message: String) {
        self.emit_core(PlayerEvent::Error { message });
        let _ = self.engine.stop();
        self.current = None;
        self.current_id = None;
        self.current_path = None;
        self.duration_frames = None;
        self.fade_issued = false;
        self.fade_target = None;
        self.state = PlaybackState::Stopped;
        self.emit_core(PlayerEvent::StateChanged {
            state: PlaybackState::Stopped,
        });
    }

    fn publish(&self) {
        let position = frames_to_duration(self.engine.position_frames(), self.current_rate);
        let duration = self
            .duration_frames
            .map(|frames| frames_to_duration(frames, self.current_rate));
        let mut guard = self.status.lock().expect("player status mutex poisoned");
        guard.state = self.state;
        guard.position = position;
        guard.duration = duration;
        guard.track = self.current_id;
        self.current_path.clone_into(&mut guard.track_path);
        guard.current_index = self.current;
        guard.playlist_length = self.playlist.len();
        guard.queue_length = self.queue.len();
        guard.repeat = self.repeat;
        guard.shuffle = self.shuffle;
        guard.volume = self.volume;
        guard.pan = self.pan;
        guard.track_rate = self.current_rate;
        guard.bitrate = self.current_bitrate;
        self.engine
            .description()
            .clone_into(&mut guard.output_description);
    }

    fn emit_mode(&self) {
        self.emit(PlayerEventKind::ModeChanged {
            repeat: self.repeat,
            shuffle: self.shuffle,
        });
    }

    /// Starts the playlist entry at `index`.
    fn start_track(&mut self, index: usize) {
        let Some(entry) = self.playlist.get(index) else {
            return;
        };
        let id = entry.id;
        let path = entry.path.clone();

        if self.start_source(path, id) {
            self.current = Some(index);
        }
    }

    /// Starts a track that is not part of the playlist.
    fn start_path(&mut self, path: PathBuf) {
        let id = self.ids.next_track();
        if self.start_source(path, id) {
            self.current = None;
        }
    }

    /// Resolves and applies the replay gain for `path` before it plays.
    ///
    /// With replay gain enabled, tag values are used when present;
    /// otherwise a loudness scan of a second decoder runs (cached by
    /// `(path, size, mtime)`). A failed scan or missing tags leaves
    /// unity gain; the preamp applies separately through the
    /// `GainStage`.
    fn apply_replay_gain(&mut self, path: &Path) {
        if !self.replay_gain.enabled {
            self.gain.set_gain_db(0.0);
            return;
        }
        let tags = read_tags(path).ok().map(|tags| tags.replay_gain);
        let (track_gain, album_gain, track_peak, album_peak) = match tags {
            Some(replay_gain) => (
                replay_gain.track_gain_db,
                replay_gain.album_gain_db,
                replay_gain.track_peak,
                replay_gain.album_peak,
            ),
            None => (None, None, None, None),
        };
        let needs_scan = track_gain.is_none() && album_gain.is_none();
        let scanned = if needs_scan {
            self.scan_loudness(path)
        } else {
            None
        };
        self.gain.set_gain_db(resolve_gain(
            track_gain,
            album_gain,
            track_peak,
            album_peak,
            scanned.as_ref(),
            &self.replay_gain,
        ));
    }

    /// Scans `path` for loudness with a second decoder, caching the
    /// result by `(path, size, mtime)`.
    ///
    /// A failed open or scan returns `None`, leaving unity gain.
    fn scan_loudness(&mut self, path: &Path) -> Option<Loudness> {
        let key = std::fs::metadata(path).ok().and_then(|metadata| {
            metadata
                .modified()
                .ok()
                .map(|modified| (path.to_path_buf(), metadata.len(), modified))
        });
        if let Some(key) = &key
            && let Some(loudness) = self.loudness_cache.get(key)
        {
            return Some(*loudness);
        }
        let mut decoder = self.opener.open(path).ok()?;
        let loudness = match loudness::scan(&mut *decoder) {
            Ok(loudness) => loudness,
            Err(err) => {
                eprintln!(
                    "rustamp: loudness scan failed for {}: {err}",
                    path.display()
                );
                None
            }
        };
        if let (Some(key), Some(loudness)) = (key, loudness) {
            self.loudness_cache.insert(key, loudness);
        }
        loudness
    }

    /// Opens `path` and hands it to the engine; returns whether playback started.
    fn start_source(&mut self, path: PathBuf, id: TrackId) -> bool {
        match self.opener.open(&path) {
            Ok(decoder) => {
                self.apply_replay_gain(&path);
                let format = decoder.format();
                self.current_rate = format.sample_rate();
                self.current_bitrate = read_bitrate(&path);
                self.duration_frames = format.frames();
                // Live streams (no known length) ignore the speed setting.
                let speed = if format.frames().is_some() {
                    self.speed
                } else {
                    1.0
                };
                match self.engine.open(decoder, 0, speed) {
                    Ok(()) => {
                        self.current_id = Some(id);
                        self.current_path = Some(path);
                        self.fade_issued = false;
                        self.fade_target = None;
                        self.set_state(PlaybackState::Playing);
                        self.emit_core(PlayerEvent::TrackStarted { track: id });
                        true
                    }
                    Err(err) => {
                        self.fail(err.to_string());
                        false
                    }
                }
            }
            Err(err) => {
                self.fail(err.to_string());
                false
            }
        }
    }

    /// Stores `speed` and, when a seekable track is playing, re-opens it
    /// at its current source position at the new speed. Live streams
    /// (no known length) keep running at their current speed.
    fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
        if self.current_path.is_some()
            && self.current_id.is_some()
            && self.duration_frames.is_some()
        {
            self.reopen_current();
        }
    }

    /// Re-opens the current track at the engine's current source position
    /// with the coordinator's stored speed.
    fn reopen_current(&mut self) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        let Some(id) = self.current_id else {
            return;
        };
        let position = self.engine.position_frames();
        match self.opener.open(&path) {
            Ok(decoder) => {
                self.apply_replay_gain(&path);
                let format = decoder.format();
                self.current_rate = format.sample_rate();
                self.duration_frames = format.frames();
                match self.engine.open(decoder, position, self.speed) {
                    Ok(()) => {
                        self.current_id = Some(id);
                        self.current_path = Some(path);
                        if self.state == PlaybackState::Paused {
                            self.engine.set_paused(true);
                        }
                    }
                    Err(err) => self.fail(err.to_string()),
                }
            }
            Err(err) => self.fail(err.to_string()),
        }
    }

    /// Picks the next playlist index, honouring shuffle and repeat.
    fn next_playlist_index(&mut self) -> Option<usize> {
        let len = self.playlist.len();
        if len == 0 {
            return None;
        }

        if self.shuffle {
            let mut candidate = self.random_index(len);
            if len > 1 && Some(candidate) == self.current {
                candidate = (candidate + 1) % len;
            }
            return Some(candidate);
        }

        match self.current {
            Some(index) if index + 1 < len => Some(index + 1),
            Some(_) if self.repeat == RepeatMode::All => Some(0),
            Some(_) => None,
            None => Some(0),
        }
    }

    fn random_index(&mut self, len: usize) -> usize {
        // xorshift64: small, fast and good enough to avoid repeating the same track.
        self.random_state ^= self.random_state << 13;
        self.random_state ^= self.random_state >> 7;
        self.random_state ^= self.random_state << 17;

        let span = u64::try_from(len).unwrap_or(1).max(1);
        usize::try_from(self.random_state % span).unwrap_or(0)
    }

    /// Starts the queued track, or the next playlist track, or stops.
    fn start_next(&mut self) {
        if let Some(path) = self.queue.pop_front() {
            self.emit(PlayerEventKind::QueueChanged {
                length: self.queue.len(),
            });
            self.start_path(path);
            return;
        }

        match self.next_playlist_index() {
            Some(index) => self.start_track(index),
            None => self.stop(),
        }
    }

    fn start_previous(&mut self) {
        let len = self.playlist.len();
        if len == 0 {
            return;
        }

        let previous = match self.current {
            Some(index) if index > 0 => index - 1,
            Some(_) if self.repeat == RepeatMode::All => len - 1,
            Some(index) => index,
            None => 0,
        };
        self.start_track(previous);
    }

    fn stop(&mut self) {
        let _ = self.engine.stop();
        self.current = None;
        self.current_id = None;
        self.current_path = None;
        self.duration_frames = None;
        self.fade_issued = false;
        self.fade_target = None;
        self.set_state(PlaybackState::Stopped);
    }

    fn handle_command(&mut self, command: &PlayerCommand) {
        match command {
            PlayerCommand::Play => {
                if self.state == PlaybackState::Paused {
                    self.engine.set_paused(false);
                    self.set_state(PlaybackState::Playing);
                } else if let Some(index) = self.current {
                    self.start_track(index);
                } else if self.queue.is_empty() && self.playlist.is_empty() {
                    self.fail("the playlist is empty".to_owned());
                } else {
                    self.start_next();
                }
            }
            PlayerCommand::Pause => {
                if self.state == PlaybackState::Playing {
                    self.engine.set_paused(true);
                    self.set_state(PlaybackState::Paused);
                }
                // Pausing cancels an in-progress crossfade.
                self.fade_issued = false;
                self.fade_target = None;
            }
            PlayerCommand::Stop => self.stop(),
            PlayerCommand::Seek { position } => {
                if self.current_id.is_some() {
                    let frame = duration_to_frames(*position, self.current_rate);
                    if let Err(err) = self.engine.seek(frame) {
                        self.emit_core(PlayerEvent::Error {
                            message: err.to_string(),
                        });
                    }
                    // Seeking cancels an in-progress crossfade.
                    self.fade_issued = false;
                    self.fade_target = None;
                }
            }
            PlayerCommand::Next => self.start_next(),
            PlayerCommand::Previous => self.start_previous(),
            PlayerCommand::PlayTrack { track } => match self.playlist.index_of(*track) {
                Some(index) => self.start_track(index),
                None => self.fail(format!("track {track} is not in the playlist")),
            },
            PlayerCommand::SetVolume { volume } => {
                self.volume = *volume;
                self.engine.set_volume(*volume);
                self.emit_core(PlayerEvent::VolumeChanged { volume: *volume });
            }
            PlayerCommand::SetPan { pan } => {
                self.pan = *pan;
                self.engine.set_pan(*pan);
                self.emit_core(PlayerEvent::PanChanged { pan: *pan });
            }
        }
    }

    fn handle_request(&mut self, request: PlayerRequest) -> bool {
        match request {
            PlayerRequest::Command(command) => self.handle_command(&command),
            PlayerRequest::AddTracks { paths } => {
                for path in paths {
                    self.playlist.push(path);
                }
                self.emit(PlayerEventKind::PlaylistChanged {
                    length: self.playlist.len(),
                });
            }
            PlayerRequest::LoadPlaylist { path } => match wa_playlist::load(&path) {
                Ok(loaded) => {
                    self.stop();
                    self.playlist = loaded;
                    self.emit(PlayerEventKind::PlaylistChanged {
                        length: self.playlist.len(),
                    });
                }
                Err(err) => self.emit_core(PlayerEvent::Error {
                    message: err.to_string(),
                }),
            },
            PlayerRequest::SavePlaylist { path } => {
                if let Err(err) = wa_playlist::save(&path, &self.playlist) {
                    self.emit_core(PlayerEvent::Error {
                        message: err.to_string(),
                    });
                }
            }
            PlayerRequest::ClearPlaylist => {
                self.stop();
                self.playlist.clear();
                self.emit(PlayerEventKind::PlaylistChanged { length: 0 });
            }
            PlayerRequest::PlayIndex { index } => {
                if index < self.playlist.len() {
                    self.start_track(index);
                } else {
                    self.emit_core(PlayerEvent::Error {
                        message: format!("playlist index {index} is out of range"),
                    });
                }
            }
            PlayerRequest::RemoveTrack { index } => match self.playlist.remove(index) {
                Ok(_) => {
                    if self.current == Some(index) {
                        self.stop();
                    } else if let Some(current) = self.current
                        && index < current
                    {
                        self.current = Some(current - 1);
                    }
                    self.emit(PlayerEventKind::PlaylistChanged {
                        length: self.playlist.len(),
                    });
                }
                Err(err) => self.emit_core(PlayerEvent::Error {
                    message: err.to_string(),
                }),
            },
            PlayerRequest::Enqueue { path } => {
                self.queue.push_back(path);
                self.emit(PlayerEventKind::QueueChanged {
                    length: self.queue.len(),
                });
            }
            PlayerRequest::ClearQueue => {
                self.queue.clear();
                self.emit(PlayerEventKind::QueueChanged { length: 0 });
            }
            PlayerRequest::SetRepeat { mode } => {
                self.repeat = mode;
                self.emit_mode();
            }
            PlayerRequest::SetShuffle { enabled } => {
                self.shuffle = enabled;
                self.emit_mode();
            }
            PlayerRequest::SetProcessor { processor } => {
                if let Err(err) = self.engine.set_processor(processor) {
                    self.fail(err.to_string());
                }
            }
            PlayerRequest::SetSpeed { speed } => self.set_speed(speed),
            PlayerRequest::TakeVisualization { reply } => {
                let _ = reply.try_send(self.engine.visualization_consumer());
            }
            PlayerRequest::Shutdown => return false,
        }
        true
    }

    /// Pre-opens the next track when the current one is within the fade
    /// window of its end, so the engine can crossfade into it.
    fn maybe_start_fade(&mut self) {
        if self.fade_frames == 0 || self.fade_issued || self.state != PlaybackState::Playing {
            return;
        }
        let Some(duration) = self.duration_frames else {
            return;
        };
        // The fade window counts output frames, so the position and the
        // length of the track are compared in the output domain too.
        let scale = f64::from(self.output_rate) / f64::from(self.current_rate);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let position = (self.engine.position_frames() as f64 * scale) as u64;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let length = (duration as f64 * scale) as u64;
        if position < length.saturating_sub(self.fade_frames as u64) {
            return;
        }
        // Resolve the next track the way `start_next` would.
        let resolved = if let Some(path) = self.queue.front() {
            Some((None, path.clone()))
        } else {
            self.next_playlist_index().and_then(|index| {
                self.playlist
                    .get(index)
                    .map(|entry| (Some(index), entry.path.clone()))
            })
        };
        let Some((index, next_path)) = resolved else {
            return;
        };
        self.fade_issued = true;
        // The next track failing to open leaves the current track playing out.
        let Ok(decoder) = self.opener.open(&next_path) else {
            return;
        };
        let format = decoder.format();
        if format
            .frames()
            .is_none_or(|frames| frames < self.fade_frames as u64)
        {
            // Too short or unknown length: no fade.
            return;
        }
        self.apply_replay_gain(&next_path);
        if self.engine.open_next(decoder, 0).is_ok() {
            let id = match index {
                Some(index) => self
                    .playlist
                    .get(index)
                    .map_or_else(|| self.ids.next_track(), |entry| entry.id),
                None => self.ids.next_track(),
            };
            self.fade_target = Some(FadeTarget {
                index,
                path: next_path,
                id,
                sample_rate: format.sample_rate(),
                frames: format.frames(),
            });
        }
    }

    fn handle_engine_event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::SourceChanged => {
                if let Some(target) = self.fade_target.take() {
                    if let Some(track) = self.current_id {
                        self.emit_core(PlayerEvent::TrackEnded { track });
                    }
                    if target.index.is_none() {
                        // The track came from the play queue: it is playing
                        // now, so it leaves the queue.
                        if self.queue.front() == Some(&target.path) {
                            self.queue.pop_front();
                            self.emit(PlayerEventKind::QueueChanged {
                                length: self.queue.len(),
                            });
                        }
                    }
                    self.current = target.index;
                    self.current_id = Some(target.id);
                    self.current_path = Some(target.path);
                    self.current_rate = target.sample_rate;
                    self.duration_frames = target.frames;
                    self.set_state(PlaybackState::Playing);
                    self.emit_core(PlayerEvent::TrackStarted { track: target.id });
                }
            }
            EngineEvent::SourceEnded => {
                if let Some(track) = self.current_id {
                    self.emit_core(PlayerEvent::TrackEnded { track });
                }

                if self.queue.is_empty()
                    && self.repeat == RepeatMode::One
                    && let Some(index) = self.current
                {
                    self.start_track(index);
                    return;
                }
                self.start_next();
            }
            EngineEvent::Underrun { frames } => self.emit_core(PlayerEvent::Underrun { frames }),
            EngineEvent::DeviceLost { reason } => {
                // The engine retries and resynchronises on its own; the
                // player keeps playing.
                self.emit_core(PlayerEvent::DeviceLost { reason });
            }
            EngineEvent::DeviceRecovered { reason } => {
                self.emit_core(PlayerEvent::DeviceRecovered { reason });
            }
            EngineEvent::Error { message } => self.fail(message),
        }
    }

    fn maybe_emit_position(&mut self) {
        if self.state != PlaybackState::Playing {
            return;
        }

        let position = frames_to_duration(self.engine.position_frames(), self.current_rate);
        if position.saturating_sub(self.last_position_event) >= POSITION_EVENT_INTERVAL {
            self.last_position_event = position;
            self.emit_core(PlayerEvent::Position { position });
        }
    }
}

/// A track a pending crossfade will promote when the fade completes.
struct FadeTarget {
    /// Playlist index of the incoming track, or `None` for queued tracks.
    index: Option<usize>,
    /// Path of the incoming track.
    path: PathBuf,
    /// Identifier assigned to the incoming track.
    id: TrackId,
    /// Sample rate of the incoming track.
    sample_rate: u32,
    /// Length of the incoming track, when known.
    frames: Option<u64>,
}

/// The opener and per-track gain configuration a coordinator is
/// started with.
struct CoordinatorSetup {
    opener: Arc<dyn DecoderOpener>,
    replay_gain: ReplayGainSettings,
    gain: GainStageHandle,
    speed: f32,
    crossfade_ms: u32,
}

/// Body of the coordinator thread.
fn coordinate(
    sink: Box<dyn OutputSink>,
    output: StreamFormat,
    setup: CoordinatorSetup,
    requests: &Receiver<PlayerRequest>,
    events: Sender<PlayerEventKind>,
    status: Arc<Mutex<PlayerStatus>>,
) {
    let CoordinatorSetup {
        opener,
        replay_gain,
        gain,
        speed,
        crossfade_ms,
    } = setup;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let fade_frames = (f64::from(crossfade_ms) * f64::from(output.sample_rate()) / 1000.0) as usize;
    let mut engine_config = EngineConfig::new(output);
    engine_config.fade_frames = fade_frames;
    let engine = match Engine::start(sink, engine_config) {
        Ok(engine) => engine,
        Err(err) => {
            let _ = events.try_send(PlayerEventKind::Core(PlayerEvent::Error {
                message: err.to_string(),
            }));
            let _ = events.try_send(PlayerEventKind::Stopped);
            return;
        }
    };

    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9_7F4A_7C15, |elapsed| {
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
        })
        | 1;

    let mut coordinator = Coordinator {
        engine,
        opener,
        replay_gain,
        gain,
        loudness_cache: HashMap::new(),
        playlist: Playlist::new(),
        queue: VecDeque::new(),
        ids: wa_core::IdGen::new(),
        current: None,
        current_id: None,
        current_path: None,
        state: PlaybackState::Stopped,
        repeat: RepeatMode::Off,
        shuffle: false,
        random_state: seed,
        volume: Volume::UNITY,
        pan: Pan::CENTER,
        current_rate: output.sample_rate(),
        current_bitrate: None,
        duration_frames: None,
        last_position_event: Duration::ZERO,
        events,
        status,
        speed,
        fade_frames,
        output_rate: output.sample_rate(),
        fade_issued: false,
        fade_target: None,
    };
    coordinator.publish();

    loop {
        while let Ok(event) = coordinator.engine.events().try_recv() {
            coordinator.handle_engine_event(event);
        }

        match requests.recv_timeout(STATUS_INTERVAL) {
            Ok(request) => {
                if !coordinator.handle_request(request) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        coordinator.maybe_start_fade();
        coordinator.maybe_emit_position();
        coordinator.publish();
    }

    coordinator.publish();
    let _ = coordinator.events.try_send(PlayerEventKind::Stopped);
    let _ = coordinator.engine.shutdown();
}

#[cfg(test)]
mod tests {
    use super::stream_url;

    #[test]
    fn http_urls_are_recognised() {
        assert_eq!(
            stream_url("http://example.invalid/audio.mp3"),
            Some("http://example.invalid/audio.mp3")
        );
        assert_eq!(
            stream_url("https://example.invalid/audio.mp3"),
            Some("https://example.invalid/audio.mp3")
        );
    }

    #[test]
    fn local_paths_are_not_urls() {
        assert_eq!(stream_url("/home/user/audio.mp3"), None);
        assert_eq!(stream_url("audio.mp3"), None);
        assert_eq!(stream_url("ftp://example.invalid/audio.mp3"), None);
    }
}
