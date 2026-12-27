//! EBU R128-style loudness measurement (ITU-R BS.1770) over a decoder.
//!
//! [`scan`] decodes the whole stream, applies K-weighting (a high-shelf stage
//! followed by an RLB high-pass stage, per channel), and measures 400 ms
//! blocks with 75% overlap. Blocks are gated at -70 LUFS absolute, then at
//! 10 LU below the mean of the surviving blocks (relative gate); the
//! integrated loudness is the mean energy of the gated blocks, converted
//! with the BS.1770 offset of -0.691. The true peak is the largest absolute
//! sample of the unweighted input, without oversampling.
//!
//! The scan reports the integrated loudness; turning it into a replay gain
//! against a target is the player's job.

use std::f64::consts::PI;

use thiserror::Error;
use wa_codec::{CodecError, Decoder};

/// Integrated loudness and true peak of a scanned stream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Integrated loudness in LUFS.
    pub integrated_lufs: f32,
    /// Peak absolute sample of the unweighted input, clamped to `1.0`.
    pub true_peak: f32,
}

/// Failure to scan a stream.
#[derive(Debug, Error)]
pub enum LoudnessError {
    /// The decoder failed while reading the stream.
    #[error(transparent)]
    Decode(#[from] CodecError),
}

/// BS.1770 loudness offset: cancels the K-weighting gain at 997 Hz.
const LOUDNESS_OFFSET: f64 = -0.691;
/// Absolute gating threshold, in LUFS.
const ABSOLUTE_GATE_LUFS: f64 = -70.0;
/// Relative gate: 10 LU below the ungated mean, i.e. a factor of 0.1 in energy.
const RELATIVE_GATE_FACTOR: f64 = 0.1;
/// Frames decoded per `read` call.
const READ_FRAMES: usize = 4096;

/// Converts a mean-square energy to loudness in LUFS.
fn energy_to_loudness(energy: f64) -> f64 {
    LOUDNESS_OFFSET + 10.0 * energy.log10()
}

/// Converts loudness in LUFS back to a mean-square energy.
fn loudness_to_energy(loudness: f64) -> f64 {
    10f64.powf((loudness - LOUDNESS_OFFSET) / 10.0)
}

/// Mean of the energies strictly above `gate`, or `None` when none survive.
fn gated_mean(energies: &[f64], gate: f64) -> Option<f64> {
    let mut sum = 0.0;
    let mut count = 0usize;
    for &energy in energies {
        if energy > gate {
            sum += energy;
            count += 1;
        }
    }
    if count > 0 {
        Some(sum / count as f64)
    } else {
        None
    }
}

/// BS.1770 channel weights by channel count, in the usual layout order
/// (L R [C] [LFE] Ls Rs): surrounds carry 1.41, the LFE is excluded, and
/// unknown layouts fall back to 1.0 everywhere.
fn channel_weights(channels: usize) -> Vec<f64> {
    match channels {
        4 => vec![1.0, 1.0, 1.41, 1.41],
        5 => vec![1.0, 1.0, 1.0, 1.41, 1.41],
        6 => vec![1.0, 1.0, 1.0, 0.0, 1.41, 1.41],
        n => vec![1.0; n],
    }
}

/// Second-order IIR section, direct form II transposed.
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn new(coefficients: (f64, f64, f64, f64, f64)) -> Self {
        let (b0, b1, b2, a1, a2) = coefficients;
        Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, sample: f64) -> f64 {
        let output = self.b0 * sample + self.z1;
        self.z1 = self.b1 * sample - self.a1 * output + self.z2;
        self.z2 = self.b2 * sample - self.a2 * output;
        output
    }
}

/// Stage-1 shelving coefficients `(b0, b1, b2, a1, a2)` for `sample_rate`.
///
/// The published BS.1770 shelf: corner at 1681.97 Hz, +3.99984 dB gain,
/// Q = 0.70718, digitised with the bilinear transform (pre-warped by `k`).
fn shelf_coefficients(sample_rate: f64) -> (f64, f64, f64, f64, f64) {
    let f0 = 1_681.974_450_955_533;
    let gain_db = 3.999_843_853_973_347;
    let q = 0.707_175_236_955_419_6;

    let k = (PI * f0 / sample_rate).tan();
    let vh = 10f64.powf(gain_db / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;

    (
        (vh + vb * k / q + k * k) / a0,
        2.0 * (k * k - vh) / a0,
        (vh - vb * k / q + k * k) / a0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    )
}

/// Stage-2 RLB high-pass coefficients `(b0, b1, b2, a1, a2)` for `sample_rate`.
///
/// Corner at 38.14 Hz, Q = 0.50033, digitised with the bilinear transform.
fn highpass_coefficients(sample_rate: f64) -> (f64, f64, f64, f64, f64) {
    let f0 = 38.135_470_876_024_44;
    let q = 0.500_327_037_323_877_3;

    let k = (PI * f0 / sample_rate).tan();
    let a0 = 1.0 + k / q + k * k;

    (
        1.0,
        -2.0,
        1.0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    )
}

/// K-weighting filter for one channel: shelf followed by high-pass.
#[derive(Debug, Clone)]
struct KWeightingFilter {
    shelf: Biquad,
    highpass: Biquad,
}

impl KWeightingFilter {
    fn new(sample_rate: u32) -> Self {
        let fs = f64::from(sample_rate);
        Self {
            shelf: Biquad::new(shelf_coefficients(fs)),
            highpass: Biquad::new(highpass_coefficients(fs)),
        }
    }

    #[inline]
    fn process(&mut self, sample: f64) -> f64 {
        self.highpass.process(self.shelf.process(sample))
    }
}

/// Scans `decoder` and returns its integrated loudness and true peak.
///
/// Returns `Ok(None)` when no 400 ms block passes the absolute gate
/// (silence, or a stream shorter than one block).
///
/// # Errors
///
/// Returns [`LoudnessError::Decode`] when the decoder fails while reading.
#[allow(clippy::cast_possible_truncation)]
pub fn scan(decoder: &mut dyn Decoder) -> Result<Option<Loudness>, LoudnessError> {
    let format = decoder.format();
    let channels = format.channels() as usize;
    let sample_rate = format.sample_rate();
    let weights = channel_weights(channels);
    let mut filters: Vec<KWeightingFilter> = (0..channels)
        .map(|_| KWeightingFilter::new(sample_rate))
        .collect();

    // Accumulate 100 ms sub-blocks of channel-weighted mean square; a gating
    // block is four consecutive sub-blocks, so consecutive blocks overlap by
    // 75% and a trailing partial sub-block never forms a block.
    let subblock_len = (sample_rate as usize + 5) / 10;
    let mut subblock_sums: Vec<f64> = Vec::new();
    let mut subblock_sum = 0.0_f64;
    let mut subblock_frames = 0usize;
    let mut true_peak: f32 = 0.0;

    let mut buffer = vec![0.0_f32; READ_FRAMES * channels];
    loop {
        let frames = decoder.read(&mut buffer)?;
        if frames == 0 {
            break;
        }
        for frame in buffer[..frames * channels].chunks_exact(channels) {
            for (channel, &sample) in frame.iter().enumerate() {
                true_peak = true_peak.max(sample.abs());
                let weighted = filters[channel].process(f64::from(sample));
                subblock_sum += weights[channel] * weighted * weighted;
            }
            subblock_frames += 1;
            if subblock_frames == subblock_len {
                subblock_sums.push(subblock_sum);
                subblock_sum = 0.0;
                subblock_frames = 0;
            }
        }
    }

    let divisor = 4.0 * subblock_len as f64;
    let block_energies: Vec<f64> = subblock_sums
        .windows(4)
        .map(|window| window.iter().sum::<f64>() / divisor)
        .collect();

    let absolute_gate = loudness_to_energy(ABSOLUTE_GATE_LUFS);
    let Some(ungated_mean) = gated_mean(&block_energies, absolute_gate) else {
        return Ok(None);
    };
    let gate = absolute_gate.max(ungated_mean * RELATIVE_GATE_FACTOR);
    let Some(mean) = gated_mean(&block_energies, gate) else {
        return Ok(None);
    };

    Ok(Some(Loudness {
        integrated_lufs: energy_to_loudness(mean) as f32,
        true_peak: true_peak.min(1.0),
    }))
}
