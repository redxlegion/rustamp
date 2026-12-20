//! Player core: transport state machine, playlist integration and event forwarding.
//!
//! The player owns a coordinator thread that drives the audio engine, keeps the playlist
//! and publishes state. Callers (a user interface, the command line, a plugin host) send
//! [`PlayerRequest`]s and observe [`PlayerEventKind`]s and [`PlayerStatus`]; none of them
//! ever touch the audio path directly.

#![forbid(unsafe_code)]

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use thiserror::Error;
use wa_audio::{AudioError, Engine, EngineConfig, EngineEvent, OutputSink};
use wa_codec::open as open_decoder;
use wa_core::time::{duration_to_frames, frames_to_duration};
use wa_core::{Pan, PlaybackState, PlayerCommand, PlayerEvent, StreamFormat, TrackId, Volume};
use wa_playlist::{Playlist, PlaylistError};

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
}

/// A request for the player.
#[derive(Debug)]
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
    /// Stop the player and release the audio device.
    Shutdown,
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
    /// Output volume.
    pub volume: Volume,
    /// Stereo balance.
    pub pan: Pan,
    /// Format the output device plays.
    pub output: StreamFormat,
    /// Description of the output backend.
    pub output_description: String,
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
    /// # Errors
    ///
    /// Returns an error when the audio engine cannot start or the coordinator thread
    /// cannot be spawned.
    pub fn start(sink: Box<dyn OutputSink>, output: StreamFormat) -> Result<Self, PlayerError> {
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
            volume: Volume::UNITY,
            pan: Pan::CENTER,
            output,
            output_description: String::new(),
        }));

        let thread_status = Arc::clone(&status);
        let thread = std::thread::Builder::new()
            .name("wa-player".to_owned())
            .spawn(move || {
                coordinate(sink, output, &request_rx, event_tx, thread_status);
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
    playlist: Playlist,
    current: Option<usize>,
    state: PlaybackState,
    volume: Volume,
    pan: Pan,
    current_rate: u32,
    duration_frames: Option<u64>,
    last_position_event: Duration,
    events: Sender<PlayerEventKind>,
    status: Arc<Mutex<PlayerStatus>>,
}

impl Coordinator {
    fn emit(&self, event: PlayerEventKind) {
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
        self.duration_frames = None;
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
        let track = self.current.and_then(|index| self.playlist.get(index));
        let mut guard = self.status.lock().expect("player status mutex poisoned");
        guard.state = self.state;
        guard.position = position;
        guard.duration = duration;
        guard.track = track.map(|entry| entry.id);
        guard.track_path = track.map(|entry| entry.path.clone());
        guard.current_index = self.current;
        guard.playlist_length = self.playlist.len();
        guard.volume = self.volume;
        guard.pan = self.pan;
        self.engine
            .description()
            .clone_into(&mut guard.output_description);
    }

    fn start_track(&mut self, index: usize) {
        let Some(entry) = self.playlist.get(index) else {
            return;
        };
        let id = entry.id;
        let path = entry.path.clone();

        match open_decoder(&path) {
            Ok(decoder) => {
                let format = decoder.format();
                self.current_rate = format.sample_rate();
                self.duration_frames = format.frames();
                match self.engine.open(decoder, 0) {
                    Ok(()) => {
                        self.current = Some(index);
                        self.set_state(PlaybackState::Playing);
                        self.emit_core(PlayerEvent::TrackStarted { track: id });
                    }
                    Err(err) => self.fail(err.to_string()),
                }
            }
            Err(err) => self.fail(err.to_string()),
        }
    }

    fn stop(&mut self) {
        let _ = self.engine.stop();
        self.current = None;
        self.duration_frames = None;
        self.set_state(PlaybackState::Stopped);
    }

    /// Moves to the next or previous track, stopping at either end of the playlist.
    fn advance(&mut self, forward: bool) {
        let Some(current) = self.current else {
            if !self.playlist.is_empty() {
                self.start_track(0);
            }
            return;
        };

        let target = if forward {
            current.checked_add(1)
        } else {
            current.checked_sub(1)
        };

        match target {
            Some(index) if index < self.playlist.len() => self.start_track(index),
            _ => self.stop(),
        }
    }

    fn handle_command(&mut self, command: &PlayerCommand) {
        match command {
            PlayerCommand::Play => match (self.current, self.state) {
                (Some(_), PlaybackState::Paused) => {
                    self.engine.set_paused(false);
                    self.set_state(PlaybackState::Playing);
                }
                (Some(index), _) => self.start_track(index),
                (None, _) => {
                    if self.playlist.is_empty() {
                        self.fail("the playlist is empty".to_owned());
                    } else {
                        self.start_track(0);
                    }
                }
            },
            PlayerCommand::Pause => {
                if self.state == PlaybackState::Playing {
                    self.engine.set_paused(true);
                    self.set_state(PlaybackState::Paused);
                }
            }
            PlayerCommand::Stop => self.stop(),
            PlayerCommand::Seek { position } => {
                if self.current.is_some() {
                    let frame = duration_to_frames(*position, self.current_rate);
                    if let Err(err) = self.engine.seek(frame) {
                        self.emit_core(PlayerEvent::Error {
                            message: err.to_string(),
                        });
                    }
                }
            }
            PlayerCommand::Next => self.advance(true),
            PlayerCommand::Previous => self.advance(false),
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

    fn handle_request(&mut self, request: &PlayerRequest) -> bool {
        match request {
            PlayerRequest::Command(command) => self.handle_command(command),
            PlayerRequest::AddTracks { paths } => {
                for path in paths {
                    self.playlist.push(path.clone());
                }
                self.emit(PlayerEventKind::PlaylistChanged {
                    length: self.playlist.len(),
                });
            }
            PlayerRequest::LoadPlaylist { path } => match wa_playlist::load(path) {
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
                if let Err(err) = wa_playlist::save(path, &self.playlist) {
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
            PlayerRequest::Shutdown => return false,
        }
        true
    }

    fn handle_engine_event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::SourceEnded => {
                if let Some(index) = self.current {
                    let track = self.playlist.get(index).map(|entry| entry.id);
                    if let Some(track) = track {
                        self.emit_core(PlayerEvent::TrackEnded { track });
                    }
                }
                let next = self.current.map_or(0, |index| index + 1);
                if next < self.playlist.len() {
                    self.start_track(next);
                } else {
                    self.stop();
                }
            }
            EngineEvent::Underrun { frames } => self.emit_core(PlayerEvent::Underrun { frames }),
            EngineEvent::DeviceLost { reason } => {
                self.emit_core(PlayerEvent::DeviceLost { reason });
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

/// Body of the coordinator thread.
fn coordinate(
    sink: Box<dyn OutputSink>,
    output: StreamFormat,
    requests: &Receiver<PlayerRequest>,
    events: Sender<PlayerEventKind>,
    status: Arc<Mutex<PlayerStatus>>,
) {
    let engine = match Engine::start(sink, EngineConfig::new(output)) {
        Ok(engine) => engine,
        Err(err) => {
            let _ = events.try_send(PlayerEventKind::Core(PlayerEvent::Error {
                message: err.to_string(),
            }));
            let _ = events.try_send(PlayerEventKind::Stopped);
            return;
        }
    };

    let mut coordinator = Coordinator {
        engine,
        playlist: Playlist::new(),
        current: None,
        state: PlaybackState::Stopped,
        volume: Volume::UNITY,
        pan: Pan::CENTER,
        current_rate: output.sample_rate(),
        duration_frames: None,
        last_position_event: Duration::ZERO,
        events,
        status,
    };
    coordinator.publish();

    loop {
        while let Ok(event) = coordinator.engine.events().try_recv() {
            coordinator.handle_engine_event(event);
        }

        match requests.recv_timeout(STATUS_INTERVAL) {
            Ok(request) => {
                if !coordinator.handle_request(&request) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        coordinator.maybe_emit_position();
        coordinator.publish();
    }

    coordinator.publish();
    let _ = coordinator.events.try_send(PlayerEventKind::Stopped);
    let _ = coordinator.engine.shutdown();
}
