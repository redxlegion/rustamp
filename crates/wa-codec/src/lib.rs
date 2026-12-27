//! Decoder abstraction for rustamp.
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

/// Opens an in-memory buffer with the decoder that matches its content.
///
/// The container is detected from the content; the buffer needs no file name.
///
/// # Errors
///
/// Returns an error when the buffer holds no decodable audio track, uses an unsupported
/// format, or is malformed.
pub fn open_bytes(bytes: &[u8]) -> Result<Box<dyn Decoder>, CodecError> {
    Ok(Box::new(SymphoniaDecoder::open_bytes(bytes)?))
}

#[cfg(test)]
mod tests {
    use super::{CodecError, open_bytes};
    use std::path::{Path, PathBuf};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/audio")
            .join(name)
    }

    #[test]
    fn open_bytes_decodes_a_wav_buffer() {
        let bytes = std::fs::read(fixture("chirp_44100_stereo.wav")).expect("read fixture");

        let mut decoder = open_bytes(&bytes).expect("open");

        assert_eq!(decoder.format().sample_rate(), 44_100);
        assert_eq!(decoder.format().channels(), 2);

        let mut buffer = vec![0.0_f32; 4_096 * 2];
        let read = decoder.read(&mut buffer).expect("read");
        assert!(read > 0, "the buffer must decode to samples");
    }

    /// The benchmark fixtures must decode to exactly one second of audio, so the
    /// decode benchmark measures the decoder and not a truncated stream.
    #[test]
    fn the_committed_fixtures_decode_to_one_second_of_audio() {
        for name in ["chirp_44100_stereo.flac", "chirp_44100_stereo.mp3"] {
            let bytes = std::fs::read(fixture(name)).expect("read fixture");

            let mut decoder = open_bytes(&bytes).expect("open");
            let mut buffer = vec![0.0_f32; 4_096 * 2];
            let mut frames = 0;
            loop {
                match decoder.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => frames += read,
                    Err(err) => panic!("{name} must decode to the end: {err}"),
                }
            }

            assert_eq!(frames, 44_100, "{name} must decode to one second");
        }
    }

    #[test]
    fn open_bytes_rejects_bytes_that_carry_no_audio() {
        let Err(err) = open_bytes(b"this is not audio, just a line of text") else {
            panic!("must fail");
        };

        assert!(matches!(err, CodecError::Unsupported { .. }), "{err}");
    }
}
