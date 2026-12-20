//! The decoder abstraction used by the audio engine.

use crate::error::CodecError;
use wa_core::StreamFormat;

/// Requested precision of a seek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekMode {
    /// Land exactly on the requested frame when the container allows it.
    Accurate,
    /// Land as close as possible, trading precision for speed.
    Coarse,
}

/// Static description of an opened stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecoderInfo {
    /// Short name of the container format, for example `WAV` or `MP3`.
    pub container: &'static str,
    /// Short name of the codec, for example `PCM` or `Vorbis`.
    pub codec: &'static str,
}

/// A decoder for one audio stream.
///
/// Implementations decode into interleaved 32-bit float samples in `[-1.0, 1.0]`. The
/// engine owns all buffers and decides how many frames to request; a decoder must not
/// allocate per call in steady state.
pub trait Decoder: Send {
    /// Returns the stream description.
    ///
    /// `StreamFormat::frames` is the exact number of playable frames when the container
    /// provides it, and already excludes encoder delay and padding.
    fn format(&self) -> StreamFormat;

    /// Returns the container and codec description.
    fn info(&self) -> &DecoderInfo;

    /// Reads decoded frames into `out`.
    ///
    /// `out` holds interleaved samples; its length must be a multiple of the channel
    /// count (any trailing samples are ignored). Returns the number of frames written,
    /// which is `0` only at end of stream. A short read before end of stream is allowed.
    ///
    /// # Errors
    ///
    /// Returns an error when the stream is malformed or unreadable.
    fn read(&mut self, out: &mut [f32]) -> Result<usize, CodecError>;

    /// Moves the read position to `frame`.
    ///
    /// Returns the position actually reached, which equals `frame` for an accurate seek
    /// on a seekable stream and may be earlier for a coarse seek or an unseekable stream.
    ///
    /// # Errors
    ///
    /// Returns an error when the stream cannot be seeked.
    fn seek(&mut self, frame: u64, mode: SeekMode) -> Result<u64, CodecError>;
}
