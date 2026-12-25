//! WSOLA time-stretch tests: duration ratio, click freedom, pitch
//! preservation, and amplitude sanity.

use wa_dsp::{WsolaError, WsolaStage, magnitude_spectrum};

const SAMPLE_RATE: usize = 44_100;

/// Runs `stage` over `input` in 4 096-frame chunks and flushes.
fn stretch(stage: &mut WsolaStage, input: &[f32]) -> Vec<f32> {
    let mut out = Vec::new();
    let mut scratch = vec![0.0_f32; 4_096 * 2];
    for chunk in input.chunks(4_096 * 2) {
        let written = stage.process(chunk, &mut scratch);
        out.extend_from_slice(&scratch[..written * 2]);
    }
    loop {
        let written = stage.flush(&mut scratch);
        out.extend_from_slice(&scratch[..written * 2]);
        if written == 0 {
            break;
        }
    }
    out
}

fn rms(samples: &[f32]) -> f32 {
    let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
    (sum / samples.len() as f32).sqrt()
}

fn spectral_centroid(samples: &[f32], sample_rate: usize) -> f32 {
    // Measure on a fixed 16 384-sample window from the middle of the buffer
    // so input and output use the same FFT size.
    let len = 16_384.min(samples.len());
    let start = samples.len().saturating_sub(len) / 2;
    let mut magnitudes = vec![0.0_f32; len / 2 + 1];
    magnitude_spectrum(&samples[start..start + len], &mut magnitudes);
    let mut weighted = 0.0f32;
    let mut total = 0.0f32;
    for (bin, magnitude) in magnitudes.iter().enumerate() {
        let freq = bin as f32 * sample_rate as f32 / len as f32;
        weighted += freq * magnitude;
        total += magnitude;
    }
    if total <= 0.0 { 0.0 } else { weighted / total }
}

/// Spectral flux: sum of positive log-magnitude deltas across 10 ms hops.
fn spectral_flux(samples: &[f32], sample_rate: usize) -> f32 {
    let hop = sample_rate / 100;
    let mut previous: Vec<f32> = Vec::new();
    let mut total = 0.0f32;
    let mut hops = 0;
    for start in (0..samples.len()).step_by(hop) {
        let end = (start + 512).min(samples.len());
        if end - start < 64 {
            break;
        }
        let mut magnitudes = vec![0.0_f32; 257];
        magnitude_spectrum(&samples[start..end], &mut magnitudes);
        if !previous.is_empty() {
            hops += 1;
            for (current, prev) in magnitudes.iter().zip(&previous) {
                let delta = (current + 1e-6).ln() - (prev + 1e-6).ln();
                if delta > 0.0 {
                    total += delta;
                }
            }
        }
        previous = magnitudes;
    }
    if hops == 0 { 0.0 } else { total / hops as f32 }
}

#[test]
fn duration_ratio_within_one_percent() {
    // 10 s of a chirp, stereo.
    let frames = SAMPLE_RATE * 10;
    let mut input = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let phase = (frame as f32 / SAMPLE_RATE as f32) * 200.0 * std::f32::consts::TAU;
        let value = phase.sin() * 0.5;
        input.push(value);
        input.push(value);
    }
    for speed in [0.5_f32, 1.5, 2.0] {
        let mut stage = WsolaStage::new(speed, 2).expect("stage");
        let out = stretch(&mut stage, &input);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let expected = (frames as f32 / speed).round() as usize;
        let ratio = out.len() / 2;
        assert!(
            (ratio as f32 / expected as f32 - 1.0).abs() < 0.01,
            "speed {speed}: output {ratio} frames, expected {expected}"
        );
    }
}

#[test]
fn no_clicks_in_stretched_output() {
    let frames = SAMPLE_RATE * 4;
    let mut input = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let phase = (frame as f32 / SAMPLE_RATE as f32) * 300.0 * std::f32::consts::TAU;
        let value = phase.sin() * 0.5;
        input.push(value);
        input.push(value);
    }
    let reference_flux = spectral_flux(&input, SAMPLE_RATE);
    for speed in [0.5_f32, 1.5, 2.0] {
        let mut stage = WsolaStage::new(speed, 2).expect("stage");
        let out = stretch(&mut stage, &input);
        let flux = spectral_flux(&out, SAMPLE_RATE);
        assert!(
            flux < reference_flux * 2.0,
            "speed {speed}: stretched flux {flux} vs reference {reference_flux}"
        );
    }
}

#[test]
fn pitch_is_preserved() {
    let frames = SAMPLE_RATE; // 1 s of 440 Hz sine, stereo.
    let mut input = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let phase = (frame as f32 / SAMPLE_RATE as f32) * 440.0 * std::f32::consts::TAU;
        let value = phase.sin() * 0.5;
        input.push(value);
        input.push(value);
    }
    let input_centroid = spectral_centroid(&input, SAMPLE_RATE);
    for speed in [0.5_f32, 1.5, 2.0] {
        let mut stage = WsolaStage::new(speed, 2).expect("stage");
        let out = stretch(&mut stage, &input);
        let centroid = spectral_centroid(&out, SAMPLE_RATE);
        assert!(
            (centroid / input_centroid - 1.0).abs() < 0.05,
            "speed {speed}: centroid {centroid} Hz vs input {input_centroid} Hz"
        );
    }
}

#[test]
fn amplitude_is_preserved() {
    let frames = SAMPLE_RATE * 2;
    let mut input = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let phase = (frame as f32 / SAMPLE_RATE as f32) * 220.0 * std::f32::consts::TAU;
        let value = phase.sin() * 0.5;
        input.push(value);
        input.push(value);
    }
    let mut stage = WsolaStage::new(1.5, 2).expect("stage");
    let out = stretch(&mut stage, &input);
    // Skip the first second (fade-in region).
    let in_rms = rms(&input[SAMPLE_RATE..]);
    let out_rms = rms(&out[SAMPLE_RATE..]);
    assert!(
        (out_rms / in_rms - 1.0).abs() < 0.10,
        "output RMS {out_rms} vs input RMS {in_rms}"
    );
}

#[test]
fn new_rejects_out_of_range_speeds() {
    assert!(matches!(
        WsolaStage::new(0.4, 2),
        Err(WsolaError::InvalidSpeed { .. })
    ));
    assert!(matches!(
        WsolaStage::new(2.1, 2),
        Err(WsolaError::InvalidSpeed { .. })
    ));
    assert!(matches!(
        WsolaStage::new(1.0, 0),
        Err(WsolaError::InvalidChannels)
    ));
}
