//! Audio processing for winamp-rs.
//!
//! Everything here runs on the decode thread or the UI thread — never on the real-time
//! output callback — and performs no allocation once constructed.

#![forbid(unsafe_code)]

pub mod equalizer;

pub use equalizer::{
    EQ_BAND_HZ, EQ_MAX_DB, Equalizer, EqualizerHandle, EqualizerSettings, db_to_gain,
};
