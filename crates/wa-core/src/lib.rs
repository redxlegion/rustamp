//! Core types shared by every crate in the workspace.
//!
//! This crate is a leaf: it depends on `std` and `serde` only. It holds the vocabulary
//! that the audio engine, the player core, the playlist system and the user interface
//! agree on — identifiers, PCM stream descriptions and buffers, gain controls,
//! playback state, and the command/event vocabulary.
//!
//! Nothing here performs I/O, owns threads, or touches a device.

#![forbid(unsafe_code)]

pub mod command;
pub mod error;
pub mod event;
pub mod fs;
pub mod gain;
pub mod ids;
pub mod pcm;
pub mod processor;
pub mod state;
pub mod time;

pub use command::PlayerCommand;
pub use error::CoreError;
pub use event::PlayerEvent;
pub use fs::{AUDIO_EXTENSIONS, scan_files};
pub use gain::{Pan, Volume};
pub use ids::{IdGen, PlaylistId, TrackId};
pub use pcm::{AudioBuffer, MAX_CHANNELS, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, StreamFormat};
pub use processor::AudioProcessor;
pub use state::PlaybackState;
