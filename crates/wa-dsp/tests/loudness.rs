//! Loudness scan behaviour.

use std::f32::consts::TAU;

use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::StreamFormat;
use wa_dsp::{Loudness, scan};

const SAMPLE_RATE: u32 = 44_100;
const FREQUENCY: f32 = 1_000.0;
const DURATION_SECS: u64 = 2;

#[derive(Debug, Clone, Copy)]
enum Wave {
    Sine { amplitude: f32 },
    Dc { level: f32 },
}

/// A synthetic decoder producing a constant-amplitude sine (or DC offset) for a
/// fixed number of frames.
struct SyntheticDecoder {
    format: StreamFormat,
    info: DecoderInfo,
    wave: Wave,
    phase: f32,
    remaining: u64,
}

impl SyntheticDecoder {
    fn sine(channels: u16, amplitude: f32, seconds: u64) -> Self {
        Self::sine_frames(channels, amplitude, seconds * u64::from(SAMPLE_RATE))
    }

    fn sine_frames(channels: u16, amplitude: f32, frames: u64) -> Self {
        Self {
            format: StreamFormat::new(SAMPLE_RATE, channels)
                .expect("format")
                .with_frames(Some(frames)),
            info: DecoderInfo {
                container: "TEST",
                codec: "SINE",
            },
            wave: Wave::Sine { amplitude },
            phase: 0.0,
            remaining: frames,
        }
    }

    fn dc(channels: u16, level: f32, seconds: u64) -> Self {
        Self {
            format: StreamFormat::new(SAMPLE_RATE, channels)
                .expect("format")
                .with_frames(Some(seconds * u64::from(SAMPLE_RATE))),
            info: DecoderInfo {
                container: "TEST",
                codec: "DC",
            },
            wave: Wave::Dc { level },
            phase: 0.0,
            remaining: seconds * u64::from(SAMPLE_RATE),
        }
    }
}

impl Decoder for SyntheticDecoder {
    fn format(&self) -> StreamFormat {
        self.format
    }

    fn info(&self) -> &DecoderInfo {
        &self.info
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize, CodecError> {
        if self.remaining == 0 {
            return Ok(0);
        }
        let channels = self.format.channels() as usize;
        let frames =
            (out.len() / channels).min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        for frame in out[..frames * channels].chunks_exact_mut(channels) {
            let sample = match self.wave {
                Wave::Sine { amplitude } => amplitude * (TAU * FREQUENCY * self.phase).sin(),
                Wave::Dc { level } => level,
            };
            for slot in frame.iter_mut() {
                *slot = sample;
            }
            self.phase += 1.0 / (SAMPLE_RATE as f32);
        }
        self.remaining -= frames as u64;
        Ok(frames)
    }

    fn seek(&mut self, _frame: u64, _mode: SeekMode) -> Result<u64, CodecError> {
        Err(CodecError::Seek {
            path: std::path::PathBuf::from("synthetic"),
            reason: "synthetic decoder does not support seeking".to_owned(),
        })
    }
}

fn scan_sine(channels: u16, amplitude: f32) -> Loudness {
    let mut decoder = SyntheticDecoder::sine(channels, amplitude, DURATION_SECS);
    scan(&mut decoder)
        .expect("scan succeeds")
        .expect("sine is measurable")
}

#[test]
fn silence_returns_none() {
    let mut decoder = SyntheticDecoder::sine(1, 0.0, DURATION_SECS);
    assert_eq!(scan(&mut decoder).expect("scan succeeds"), None);
}

#[test]
fn doubling_amplitude_adds_six_lu() {
    let loud = scan_sine(1, 1.0);
    let quiet = scan_sine(1, 0.5);
    let diff = loud.integrated_lufs - quiet.integrated_lufs;
    assert!(
        (diff - 6.02).abs() < 0.1,
        "doubling amplitude should add about 6.02 LU, got {diff} LU"
    );
}

#[test]
fn true_peak_reports_amplitude() {
    let result = scan_sine(1, 0.5);
    assert!(
        (result.true_peak - 0.5).abs() < 0.02,
        "true_peak {} should be within 0.02 of 0.5",
        result.true_peak
    );
    assert!(result.true_peak <= 1.0);
}

#[test]
fn dc_offset_is_gated_out_or_quiet() {
    let mut decoder = SyntheticDecoder::dc(1, 0.5, DURATION_SECS);
    match scan(&mut decoder).expect("scan succeeds") {
        None => {}
        Some(result) => {
            let sine = scan_sine(1, 0.5);
            assert!(
                result.integrated_lufs < -20.0,
                "DC offset measured {} LUFS, expected below -20",
                result.integrated_lufs
            );
            assert!(
                result.integrated_lufs < sine.integrated_lufs - 10.0,
                "DC offset ({}) should be at least 10 LU below the sine ({})",
                result.integrated_lufs,
                sine.integrated_lufs
            );
        }
    }
}

#[test]
fn stereo_doubles_energy_over_mono() {
    let stereo = scan_sine(2, 0.5);
    let mono = scan_sine(1, 0.5);
    let diff = stereo.integrated_lufs - mono.integrated_lufs;
    assert!(
        (diff - 3.01).abs() < 0.1,
        "stereo should read about 3.01 LU above mono, got {diff} LU"
    );
}

#[test]
fn stream_shorter_than_a_block_returns_none() {
    // 4096 frames at 44.1 kHz is about 93 ms: no complete 400 ms block.
    let mut decoder = SyntheticDecoder::sine_frames(1, 0.5, 4096);
    assert_eq!(scan(&mut decoder).expect("scan succeeds"), None);
}
