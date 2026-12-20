//! Decoder behaviour against the committed audio fixtures.
//!
//! Assertions are about decoded content — frame counts, formats and sample values — never
//! about file bytes, because re-encoding a fixture changes its bytes.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::path::{Path, PathBuf};
use wa_codec::{Decoder, SeekMode, open};

const LOSSLESS: [&str; 2] = ["chirp_44100_stereo.wav", "chirp_44100_stereo.flac"];
const LOSSY: [&str; 3] = [
    "chirp_44100_stereo.ogg",
    "chirp_44100_stereo.mp3",
    "chirp_44100_stereo.m4a",
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

fn malformed(name: &str) -> PathBuf {
    fixture(&format!("malformed/{name}"))
}

fn all_fixtures() -> Vec<&'static str> {
    LOSSLESS.into_iter().chain(LOSSY).collect()
}

fn open_fixture(path: &Path) -> Box<dyn Decoder> {
    open(path).unwrap_or_else(|err| panic!("open {}: {err}", path.display()))
}

/// Decodes a whole file, returning interleaved samples and the channel count.
fn decode_all(path: &Path) -> (Vec<f32>, usize) {
    let mut decoder = open_fixture(path);
    let channels = usize::from(decoder.format().channels());
    let mut samples = Vec::new();
    let mut chunk = vec![0.0_f32; channels * 1024];

    loop {
        let frames = decoder
            .read(&mut chunk)
            .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        if frames == 0 {
            break;
        }
        samples.extend_from_slice(&chunk[..frames * channels]);
    }

    (samples, channels)
}

#[test]
fn decoded_length_matches_the_reported_frame_count() {
    for name in all_fixtures() {
        let path = fixture(name);
        let mut decoder = open_fixture(&path);
        let format = decoder.format();
        let expected = format
            .frames()
            .unwrap_or_else(|| panic!("{name}: container did not report a frame count"));
        let channels = usize::from(format.channels());

        let mut total = 0_u64;
        let mut chunk = vec![0.0_f32; channels * 512];
        loop {
            let frames = decoder
                .read(&mut chunk)
                .unwrap_or_else(|err| panic!("read {name}: {err}"));
            if frames == 0 {
                break;
            }
            total += frames as u64;
        }

        assert_eq!(total, expected, "{name}: decoded frames");
    }
}

#[test]
fn fixtures_report_the_expected_stream_formats() {
    let cases = [
        ("chirp_44100_stereo.wav", 44_100, 2),
        ("chirp_44100_stereo.flac", 44_100, 2),
        ("chirp_44100_stereo.ogg", 44_100, 2),
        ("chirp_44100_stereo.mp3", 44_100, 2),
        ("chirp_44100_stereo.m4a", 44_100, 2),
        ("tone_48000_mono.wav", 48_000, 1),
    ];

    for (name, sample_rate, channels) in cases {
        let decoder = open_fixture(&fixture(name));
        let format = decoder.format();
        assert_eq!(format.sample_rate(), sample_rate, "{name}");
        assert_eq!(format.channels(), channels, "{name}");
    }
}

#[test]
fn decoded_audio_keeps_channels_distinct_and_ordered() {
    // The left channel sweeps up from 440 Hz, the right from 880 Hz. In the first 50 ms the
    // left channel therefore crosses zero about 44 times and the right about 88, which
    // catches swapped, dropped or duplicated channels.
    let (samples, channels) = decode_all(&fixture("chirp_44100_stereo.wav"));
    assert_eq!(channels, 2);
    assert_eq!(samples.len() / channels, 44_100);

    let peak = |channel: usize| -> f32 {
        samples
            .iter()
            .skip(channel)
            .step_by(channels)
            .fold(0.0_f32, |acc, sample| acc.max(sample.abs()))
    };
    assert!(peak(0) > 0.3, "left channel is silent");
    assert!(peak(1) > 0.3, "right channel is silent");

    let crossings = |channel: usize, window_frames: usize| -> usize {
        samples
            .iter()
            .skip(channel)
            .step_by(channels)
            .take(window_frames)
            .copied()
            .collect::<Vec<f32>>()
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count()
    };

    let window = 2_205; // 50 ms at 44.1 kHz
    let left = crossings(0, window);
    let right = crossings(1, window);
    assert!(
        (36..=52).contains(&left),
        "left channel crossings in 50 ms: {left}"
    );
    assert!(
        (76..=100).contains(&right),
        "right channel crossings in 50 ms: {right}"
    );

    let duplicated = samples
        .iter()
        .step_by(channels)
        .zip(samples.iter().skip(1).step_by(channels))
        .all(|(left, right)| (left - right).abs() < 1e-6);
    assert!(!duplicated, "channels must not be copies of each other");
}

#[test]
fn accurate_seek_lands_on_the_requested_frame() {
    for name in all_fixtures() {
        let path = fixture(name);
        let (reference, channels) = decode_all(&path);
        let total_frames = (reference.len() / channels) as u64;

        for target in [0_u64, 1, 1_000, total_frames / 2, total_frames - 1] {
            let mut decoder = open_fixture(&path);
            let position = decoder
                .seek(target, SeekMode::Accurate)
                .unwrap_or_else(|err| panic!("seek {name} to {target}: {err}"));
            assert_eq!(position, target, "{name}: seek position");

            let mut chunk = vec![0.0_f32; channels * 256];
            let frames = decoder
                .read(&mut chunk)
                .unwrap_or_else(|err| panic!("read after seek in {name}: {err}"));
            let expected_frames = (total_frames - target).min(256) as usize;
            assert_eq!(frames, expected_frames, "{name}: frames after seek");

            let start = target as usize * channels;
            let expected = &reference[start..start + frames * channels];
            let actual = &chunk[..frames * channels];

            if LOSSLESS.contains(&name) {
                assert_eq!(actual, expected, "{name}: samples after seek to {target}");
            } else {
                // Lossy decoders restart at a packet boundary, so samples may differ slightly
                // from a continuous decode; they must still be the same audio.
                let worst = actual
                    .iter()
                    .zip(expected)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0_f32, f32::max);
                assert!(
                    worst < 0.1,
                    "{name}: samples after seek to {target} differ by {worst}"
                );
            }
        }
    }
}

#[test]
fn seeking_to_the_last_frame_leaves_exactly_one_frame() {
    for name in all_fixtures() {
        let path = fixture(name);
        let mut decoder = open_fixture(&path);
        let format = decoder.format();
        let channels = usize::from(format.channels());
        let frames = format.frames().expect("frame count");

        let position = decoder
            .seek(frames - 1, SeekMode::Accurate)
            .unwrap_or_else(|err| panic!("seek {name}: {err}"));
        assert_eq!(position, frames - 1, "{name}");

        let mut chunk = vec![0.0_f32; channels * 16];
        assert_eq!(decoder.read(&mut chunk).expect("read"), 1, "{name}");
        assert_eq!(decoder.read(&mut chunk).expect("read at end"), 0, "{name}");
    }
}

#[test]
fn end_of_stream_is_stable() {
    let mut decoder = open_fixture(&fixture("tone_48000_mono.wav"));
    let mut chunk = vec![0.0_f32; 4096];

    let mut total = 0_u64;
    while decoder.read(&mut chunk).expect("read") != 0 {
        total += 1;
    }

    // Repeated reads at end of stream keep returning zero instead of erroring or looping.
    assert_eq!(decoder.read(&mut chunk).expect("read"), 0);
    assert_eq!(decoder.read(&mut chunk).expect("read"), 0);
    assert!(total > 0);
}

#[test]
fn read_ignores_a_trailing_partial_frame() {
    let mut decoder = open_fixture(&fixture("chirp_44100_stereo.wav"));
    let mut buffer = vec![0.0_f32; 2 * 4 + 1];

    let frames = decoder.read(&mut buffer).expect("read");

    assert_eq!(frames, 4);
    assert_eq!(buffer[8], 0.0, "the stray sample must be left untouched");
}

#[test]
fn read_into_an_empty_buffer_returns_zero() {
    let mut decoder = open_fixture(&fixture("chirp_44100_stereo.wav"));

    assert_eq!(decoder.read(&mut []).expect("read"), 0);
}

#[test]
fn undecodable_files_are_rejected_with_their_path() {
    for name in ["empty.wav", "garbage.bin", "not_audio.txt"] {
        let path = malformed(name);
        let err = open(&path)
            .err()
            .unwrap_or_else(|| panic!("{name} must not open"));
        assert_eq!(err.path(), path, "{name}");
    }
}

#[test]
fn truncated_and_empty_streams_never_invent_audio() {
    for name in ["truncated.wav", "header_only.wav"] {
        let path = malformed(name);
        let Ok(mut decoder) = open(&path) else {
            // Refusing to open a damaged file is an acceptable outcome.
            continue;
        };

        let channels = usize::from(decoder.format().channels());
        let mut chunk = vec![0.0_f32; channels * 1024];
        let mut total = 0_u64;
        let outcome = loop {
            match decoder.read(&mut chunk) {
                Ok(0) => break Ok(total),
                Ok(frames) => total += frames as u64,
                Err(_) => break Err(total),
            }
        };

        match outcome {
            Ok(frames) | Err(frames) => {
                assert!(frames < 44_100, "{name} decoded {frames} frames");
            }
        }
    }
}

#[test]
fn decoder_reports_container_and_codec() {
    let decoder = open_fixture(&fixture("chirp_44100_stereo.wav"));
    let info = decoder.info();

    let container = info.container.to_ascii_uppercase();
    let codec = info.codec.to_ascii_uppercase();
    assert!(
        container.contains("WAV") || container.contains("RIFF"),
        "unexpected container: {container}"
    );
    assert!(codec.contains("PCM"), "unexpected codec: {codec}");
}

#[test]
fn mono_fixtures_decode_to_one_channel() {
    let (samples, channels) = decode_all(&fixture("tone_48000_mono.wav"));

    assert_eq!(channels, 1);
    assert_eq!(samples.len(), 48_000);
}
