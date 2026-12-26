//! Audio engine for winamp-rs.
//!
//! The engine owns the decode loop, the resampler, the mixer and the position clock
//! ([ADR-0003](../../../docs/architecture/adr/0003-audio-pipeline-ownership.md)):
//!
//! ```text
//! decoder -> resampler -> channel mix -> gain -> SPSC ring -> output callback
//! ```
//!
//! Codecs come from [`wa_codec`]; output backends implement [`OutputSink`]. The real-time
//! side ([`AudioSource`]) never allocates, locks or logs.

#![forbid(unsafe_code)]

mod dsp;
mod engine;
mod error;
mod resample;
mod ring;
mod session;
mod sink;
mod tap;

pub use dsp::{ChannelLayout, ChannelMix, Gain};
pub use engine::{Engine, EngineCommand, EngineConfig, EngineEvent};
pub use error::{AudioError, OutputError};
pub use resample::ResamplerStage;
pub use ring::{RingConsumer, RingProducer, audio_ring};
pub use session::Session;
pub use sink::{AudioSource, NullPump, NullSink, OutputSink, Pacing, SinkConfig};
pub use tap::VisualizationTap;
pub use wa_core::AudioProcessor;
