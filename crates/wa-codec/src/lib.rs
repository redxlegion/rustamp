//! Decoder abstraction for winamp-rs.
//!
//! This crate owns the boundary between the audio engine and concrete decoders: the
//! [`Decoder`] trait, an error taxonomy that always names the offending file, and the
//! symphonia-backed implementation that covers every format the pure-Rust stack supports
//! ([ADR-0004](../../../docs/architecture/adr/0004-decoding-stack-symphonia.md)).
//!
//! Decoders produce interleaved 32-bit float samples. Gapless trimming (encoder delay and
//! padding) is enabled, so decoded frame counts match the playable length of the stream.

#![forbid(unsafe_code)]

mod decoder;
mod error;
mod symphonia;

pub use decoder::{Decoder, DecoderInfo, SeekMode};
pub use error::CodecError;
pub use symphonia::SymphoniaDecoder;

use std::path::Path;

/// Opens `path` with the decoder that matches its content.
///
/// The file extension is used only as a hint; the container is detected from the content.
///
/// # Errors
///
/// Returns an error when the file cannot be opened, contains no decodable audio track,
/// uses an unsupported format, or is malformed.
pub fn open(path: &Path) -> Result<Box<dyn Decoder>, CodecError> {
    Ok(Box::new(SymphoniaDecoder::open(path)?))
}

/// Opens the HTTP stream at `url` with the decoder that matches its content.
///
/// The URL's file extension is used only as a hint; the container is detected from the
/// content. A server that serves a file with a known length can be seeked, a live stream
/// cannot.
///
/// # Errors
///
/// Returns an error when the URL cannot be reached, holds no decodable audio track, uses
/// an unsupported format, or is malformed.
pub fn open_url(url: &str) -> Result<Box<dyn Decoder>, CodecError> {
    Ok(Box::new(SymphoniaDecoder::open_url(url)?))
}
