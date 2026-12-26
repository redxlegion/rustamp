//! Gapless verification against the LAME-tagged MP3 fixture.
//!
//! The MP3 fixture carries LAME encoder-delay and padding information. Symphonia trims
//! those frames, so the decoded length matches the WAV reference exactly and the samples
//! line up at both ends.

use std::path::{Path, PathBuf};
use wa_codec::open;

/// Frames compared at the start and at the end of the stream.
const EDGE_FRAMES: usize = 1_024;

/// Maximum absolute sample difference the lossy MP3 may show.
const LOSSY_TOLERANCE: f32 = 0.05;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// Decodes a whole file, returning the interleaved samples and the declared length.
fn decode(path: &Path) -> (Vec<f32>, Option<u64>) {
    let mut decoder = open(path).unwrap_or_else(|err| panic!("open {}: {err}", path.display()));
    let declared = decoder.format().frames();
    let channels = usize::from(decoder.format().channels());
    let mut samples = Vec::new();
    let mut buffer = vec![0.0_f32; 4_096 * channels];
    loop {
        let frames = decoder
            .read(&mut buffer)
            .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        if frames == 0 {
            break;
        }
        samples.extend_from_slice(&buffer[..frames * channels]);
    }
    (samples, declared)
}

/// Largest absolute difference between two sample slices.
fn max_difference(left: &[f32], right: &[f32]) -> f32 {
    left.iter()
        .zip(right)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max)
}

#[test]
fn mp3_trimmed_length_matches_the_wav_reference() {
    let (mp3, mp3_declared) = decode(&fixture("chirp_44100_stereo.mp3"));
    let (wav, wav_declared) = decode(&fixture("chirp_44100_stereo.wav"));

    assert_eq!(
        mp3.len(),
        wav.len(),
        "the trimmed MP3 is not as long as the WAV reference"
    );
    assert_eq!(
        mp3_declared,
        Some((mp3.len() / 2) as u64),
        "the MP3 frame count does not match the decoded frame count"
    );
    assert_eq!(
        wav_declared,
        Some((wav.len() / 2) as u64),
        "the WAV frame count does not match the decoded frame count"
    );
}

#[test]
fn mp3_edges_match_the_wav_reference() {
    let (mp3, _) = decode(&fixture("chirp_44100_stereo.mp3"));
    let (wav, _) = decode(&fixture("chirp_44100_stereo.wav"));

    let edge = EDGE_FRAMES * 2;
    let head = max_difference(&mp3[..edge], &wav[..edge]);
    let tail = max_difference(&mp3[mp3.len() - edge..], &wav[wav.len() - edge..]);

    assert!(
        head < LOSSY_TOLERANCE,
        "the first {EDGE_FRAMES} frames differ by {head}"
    );
    assert!(
        tail < LOSSY_TOLERANCE,
        "the last {EDGE_FRAMES} frames differ by {tail}"
    );
}
