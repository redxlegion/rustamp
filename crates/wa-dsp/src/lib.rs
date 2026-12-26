//! Audio processing for winamp-rs.
//!
//! Everything here runs on the decode thread or the UI thread — never on the real-time
//! output callback — and performs no allocation once constructed.

#![forbid(unsafe_code)]

pub mod analyser;
pub mod chain;
pub mod equalizer;
pub mod loudness;
pub mod wsola;

pub use analyser::{
    SPECTRUM_BINS, SpectrumAnalyser, SpectrumFrame, WINDOW_SIZE, hann_window, magnitude_spectrum,
};
pub use chain::{DspChain, DspStage, GainStage, GainStageHandle};
pub use equalizer::{
    EQ_BAND_HZ, EQ_MAX_DB, Equalizer, EqualizerHandle, EqualizerSettings, db_to_gain,
};
pub use loudness::{Loudness, LoudnessError, scan};
pub use wsola::{WsolaError, WsolaStage};
