//! Decoder support for the extended container and codec set.
//!
//! Every fixture holds the same chirp as the WAV reference, so a decoded file must
//! report the same rate and channel count. AIFF and Matroska carry the exact length;
//! ADPCM pads its last block, so its length is only known up to that block.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::path::{Path, PathBuf};
use wa_codec::open;

/// The fixtures that must decode like the WAV reference.
const FIXTURES: [&str; 3] = [
    "chirp_44100_stereo.aif",
    "chirp_44100_stereo.mkv",
    "chirp_44100_stereo_adpcm.wav",
];

/// The fixtures whose length matches the reference exactly.
const FIXTURES_WITH_EXACT_LENGTH: [&str; 2] = ["chirp_44100_stereo.aif", "chirp_44100_stereo.mkv"];

/// The reference length of the chirp, in frames.
const REFERENCE_FRAMES: u64 = 44_100;

/// Samples an IMA ADPCM block holds, the padding a lossy block codec leaves behind.
const ADPCM_BLOCK_SAMPLES: u64 = 1_022;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// Decodes a whole file and returns the number of frames.
fn decode_frames(path: &Path) -> u64 {
    let mut decoder = open(path).unwrap_or_else(|err| panic!("open {}: {err}", path.display()));
    let channels = usize::from(decoder.format().channels());
    let mut buffer = vec![0.0_f32; 4_096 * channels];
    let mut frames = 0_u64;
    loop {
        let read = decoder
            .read(&mut buffer)
            .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        if read == 0 {
            break;
        }
        frames += read as u64;
    }
    frames
}

#[test]
fn the_extended_fixtures_decode_like_the_wav_reference() {
    for name in FIXTURES {
        let path = fixture(name);
        let decoder = open(&path).unwrap_or_else(|err| panic!("open {}: {err}", path.display()));
        let format = decoder.format();
        assert_eq!(format.sample_rate(), 44_100, "{name}: sample rate");
        assert_eq!(format.channels(), 2, "{name}: channels");

        let frames = decode_frames(&path);
        if FIXTURES_WITH_EXACT_LENGTH.contains(&name) {
            assert_eq!(frames, REFERENCE_FRAMES, "{name}: decoded {frames} frames");
        } else {
            // The ADPCM encoder fills its last block, so the file is up to
            // one block longer than the chirp it holds.
            assert!(
                frames > REFERENCE_FRAMES && frames - REFERENCE_FRAMES <= ADPCM_BLOCK_SAMPLES,
                "{name}: decoded {frames} frames"
            );
        }
        if name != "chirp_44100_stereo.mkv" {
            assert_eq!(
                format.frames(),
                Some(frames),
                "{name}: the declared length must match the decoded length"
            );
        }
    }
}

#[test]
fn the_mkv_fixture_holds_flac() {
    let path = fixture("chirp_44100_stereo.mkv");
    let decoder = open(&path).expect("open");
    assert_eq!(decoder.info().container, "matroska");
    assert_eq!(decoder.info().codec, "flac");
    // Matroska carries no mandatory duration, so the length is unknown
    // until the stream ends.
    assert_eq!(decoder.format().frames(), None);
}
