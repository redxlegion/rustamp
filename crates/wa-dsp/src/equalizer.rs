//! Ten-band graphic equalizer.
//!
//! The classic Winamp equalizer is a preamp followed by ten peaking filters at fixed
//! centre frequencies. This implementation keeps the same shape: coefficients are derived
//! once per settings change, filter state is per channel, and processing happens in place
//! without allocation — it runs on the decode thread, never on the output callback.
//!
//! Settings live behind an [`EqualizerHandle`] so the UI can change them while audio is
//! playing; the processor picks the new values up at the start of its next block.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use wa_core::{AudioProcessor, StreamFormat};

use crate::chain::DspStage;

/// Centre frequencies of the ten bands, in hertz.
pub const EQ_BAND_HZ: [f32; 10] = [
    60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0,
];

/// Largest boost or cut a band and the preamp accept, in decibels.
pub const EQ_MAX_DB: f32 = 12.0;

/// Number of channels the filter state covers; streams with more channels pass through
/// unprocessed beyond this count.
const MAX_EQ_CHANNELS: usize = wa_core::MAX_CHANNELS as usize;

/// Equalizer configuration shared between the UI and the audio path.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EqualizerSettings {
    /// Whether the equalizer is applied at all.
    pub enabled: bool,
    /// Preamp gain in decibels, clamped to ±[`EQ_MAX_DB`].
    pub preamp_db: f32,
    /// Per-band gain in decibels, clamped to ±[`EQ_MAX_DB`].
    pub bands_db: [f32; 10],
}

impl EqualizerSettings {
    /// Returns a copy with every gain clamped to ±[`EQ_MAX_DB`].
    #[must_use]
    pub fn clamped(self) -> Self {
        let mut bands = self.bands_db;
        for band in &mut bands {
            *band = clamp_db(*band);
        }
        Self {
            enabled: self.enabled,
            preamp_db: clamp_db(self.preamp_db),
            bands_db: bands,
        }
    }
}

/// Settings published for the audio path.
///
/// The fields are atomics rather than a mutex-protected struct: the decode thread reads
/// them once per block and must never block or allocate. `version` is a sequence number
/// used as a seqlock: writers bump it to odd before storing the fields and to even
/// after, and readers retry while it is odd or changes during the read, so a reader
/// never sees a torn mixture of two settings.
#[derive(Debug, Default)]
struct Shared {
    enabled: AtomicBool,
    preamp_bits: AtomicU32,
    bands_bits: [AtomicU32; 10],
    version: AtomicU64,
}

impl Shared {
    fn store(&self, settings: EqualizerSettings) {
        // Odd sequence: a write is in progress.
        self.version.fetch_add(1, Ordering::AcqRel);
        self.enabled.store(settings.enabled, Ordering::Relaxed);
        self.preamp_bits
            .store(settings.preamp_db.to_bits(), Ordering::Relaxed);
        for (slot, band) in self.bands_bits.iter().zip(settings.bands_db) {
            slot.store(band.to_bits(), Ordering::Relaxed);
        }
        // Even sequence: the fields are published.
        self.version.fetch_add(1, Ordering::Release);
    }

    fn load(&self) -> EqualizerSettings {
        let mut bands_db = [0.0_f32; 10];
        for (slot, band) in self.bands_bits.iter().zip(&mut bands_db) {
            *band = f32::from_bits(slot.load(Ordering::Relaxed));
        }

        EqualizerSettings {
            enabled: self.enabled.load(Ordering::Relaxed),
            preamp_db: f32::from_bits(self.preamp_bits.load(Ordering::Relaxed)),
            bands_db,
        }
    }
}

/// Cloneable handle to the settings an [`Equalizer`] reads while it processes.
///
/// Clones share one set of values, so the UI and the audio path always agree.
#[derive(Debug, Clone, Default)]
pub struct EqualizerHandle {
    shared: Arc<Shared>,
}

impl EqualizerHandle {
    /// Creates a handle holding `settings`.
    #[must_use]
    pub fn new(settings: EqualizerSettings) -> Self {
        let handle = Self::default();
        handle.set(settings);
        handle
    }

    /// Returns the current settings, read consistently.
    #[must_use]
    pub fn settings(&self) -> EqualizerSettings {
        self.snapshot().0
    }

    /// Replaces the settings; the equalizer picks them up on its next block.
    pub fn set(&self, settings: EqualizerSettings) {
        self.shared.store(settings);
    }

    /// Returns a consistent snapshot of the settings and the version it belongs to.
    fn snapshot(&self) -> (EqualizerSettings, u64) {
        loop {
            let before = self.shared.version.load(Ordering::Acquire);
            if before % 2 == 1 {
                // A write is in progress.
                continue;
            }
            let settings = self.shared.load();
            let after = self.shared.version.load(Ordering::Acquire);
            if before == after {
                return (settings, before);
            }
        }
    }
}

/// Normalised biquad coefficients.
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Biquad {
    /// A filter that passes samples through untouched.
    const PASSTHROUGH: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    /// RBJ peaking filter with `db` gain at `frequency`, `q` bandwidth factor.
    fn peaking(frequency: f32, sample_rate: f32, db: f32, q: f32) -> Self {
        // Bands above the usable range would alias; leave them out of the cascade.
        if frequency >= sample_rate * 0.45 {
            return Self::PASSTHROUGH;
        }

        let amplitude = 10.0_f32.powf(db / 40.0);
        let omega = TAU * frequency / sample_rate;
        let (sin, cos) = omega.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha / amplitude;

        Self {
            b0: (1.0 + alpha * amplitude) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * amplitude) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / amplitude) / a0,
        }
    }
}

/// Transposed direct-form II state for one biquad.
#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    fn process(&mut self, coefficients: &Biquad, sample: f32) -> f32 {
        let output = coefficients.b0 * sample + self.z1;
        self.z1 = coefficients.b1 * sample - coefficients.a1 * output + self.z2;
        self.z2 = coefficients.b2 * sample - coefficients.a2 * output;
        output
    }
}

/// Ten-band graphic equalizer: a preamp followed by a cascade of peaking biquads.
#[derive(Debug)]
pub struct Equalizer {
    handle: EqualizerHandle,
    sample_rate: u32,
    applied_version: Option<u64>,
    enabled: bool,
    preamp: f32,
    coefficients: [Biquad; 10],
    state: [[BiquadState; 10]; MAX_EQ_CHANNELS],
}

impl Equalizer {
    /// Creates an equalizer that reads its settings from `handle`.
    #[must_use]
    pub fn new(handle: &EqualizerHandle) -> Self {
        Self {
            handle: handle.clone(),
            sample_rate: 0,
            applied_version: None,
            enabled: false,
            preamp: 1.0,
            coefficients: [Biquad::PASSTHROUGH; 10],
            state: [[BiquadState::default(); 10]; MAX_EQ_CHANNELS],
        }
    }

    /// Declares the sample rate the next block will use.
    ///
    /// [`Equalizer::process`] also adapts on its own, so this is only needed when the
    /// caller wants the coefficients prepared before the first block arrives.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate;
        self.applied_version = None;
    }

    /// Clears all filter state.
    pub fn reset(&mut self) {
        self.state = [[BiquadState::default(); 10]; MAX_EQ_CHANNELS];
    }

    /// Processes interleaved samples in place.
    ///
    /// The preamp is applied before the bands. A trailing partial frame is left
    /// untouched, because its channel alignment is unknown.
    pub fn process(&mut self, samples: &mut [f32], format: StreamFormat) {
        let channels = usize::from(format.channels()).min(MAX_EQ_CHANNELS);
        if samples.is_empty() || channels == 0 {
            return;
        }

        self.refresh(format.sample_rate());
        if !self.enabled {
            return;
        }

        let coefficients = &self.coefficients;
        let preamp = self.preamp;

        for frame in samples.chunks_exact_mut(channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let mut value = *sample * preamp;
                let state = &mut self.state[channel];
                for (band, coefficients) in coefficients.iter().enumerate() {
                    value = state[band].process(coefficients, value);
                }
                *sample = value;
            }
        }
    }

    /// Re-derives the coefficients when the settings or the sample rate changed.
    fn refresh(&mut self, sample_rate: u32) {
        let (settings, version) = self.handle.snapshot();
        let rate_changed = sample_rate != self.sample_rate;
        if !rate_changed && self.applied_version == Some(version) {
            return;
        }

        self.sample_rate = sample_rate;
        self.applied_version = Some(version);

        let settings = settings.clamped();
        self.enabled = settings.enabled;
        if !settings.enabled {
            return;
        }

        self.preamp = db_to_gain(settings.preamp_db);
        let rate = sample_rate as f32;
        for (index, coefficient) in self.coefficients.iter_mut().enumerate() {
            *coefficient = Biquad::peaking(
                EQ_BAND_HZ[index],
                rate,
                settings.bands_db[index],
                band_q(index),
            );
        }
    }
}

/// Quality factor for band `index`, derived from the spacing of its neighbours.
fn band_q(index: usize) -> f32 {
    let centre = EQ_BAND_HZ[index];
    let lower = if index == 0 {
        centre / 2.0
    } else {
        EQ_BAND_HZ[index - 1]
    };
    let upper = if index == EQ_BAND_HZ.len() - 1 {
        centre * 2.0
    } else {
        EQ_BAND_HZ[index + 1]
    };

    centre / ((upper - lower) / 2.0)
}

fn clamp_db(db: f32) -> f32 {
    if db.is_nan() {
        0.0
    } else {
        db.clamp(-EQ_MAX_DB, EQ_MAX_DB)
    }
}

/// Converts decibels into a linear gain factor.
#[must_use]
pub fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

impl AudioProcessor for Equalizer {
    fn process(&mut self, samples: &mut [f32], format: StreamFormat) {
        // The inherent method has the same signature; call it explicitly so the trait
        // implementation never recurses into itself.
        Equalizer::process(self, samples, format);
    }

    fn reset(&mut self) {
        Equalizer::reset(self);
    }
}

impl DspStage for Equalizer {
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize {
        let channels = usize::from(format.channels());
        if channels == 0 {
            return 0;
        }
        let written = input.len().min(output.len());
        output[..written].copy_from_slice(&input[..written]);
        // The inherent method has the same signature; call it explicitly so the trait
        // implementation never recurses into itself.
        Equalizer::process(self, output, format);
        written / channels
    }

    fn reset(&mut self) {
        Equalizer::reset(self);
    }
}
