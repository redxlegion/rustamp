//! A chain of DSP stages.
//!
//! A [`DspStage`] transforms a block of interleaved samples into a (possibly
//! differently sized) block, with `2 * input_frames` of headroom in its output
//! buffer and a return value bounded to `input_frames / 2 ..= 2 * input_frames`.
//! [`DspChain`] runs stages in order, ping-ponging between two scratch buffers
//! that grow when a larger block arrives and are never shrunk, and clamps the
//! final stage's output back to the input frame count before writing it into the
//! caller's buffer — truncating when the final stage produced more frames and
//! silence-padding when it produced fewer.
//!
//! Everything here runs on the decode thread, never on the output callback.

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use wa_core::{AudioProcessor, StreamFormat};

use crate::equalizer::db_to_gain;

/// One stage in a [`DspChain`].
///
/// `output` always has room for at least `2 * input.len()` samples
/// (frames × channels). Implementations return the number of frames written,
/// which must lie in `input_frames / 2 ..= 2 * input_frames`; the chain clamps
/// out-of-range returns before feeding the next stage.
pub trait DspStage: Send {
    /// Transforms `input` into `output`, returning the frames written.
    ///
    /// `output` has room for at least `2 * input.len()` samples; the return
    /// value must lie in `input_frames / 2 ..= 2 * input_frames`, where
    /// `input_frames` is `input.len() / format.channels()`.
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize;

    /// Clears any state carried between blocks, for example filter memory.
    fn reset(&mut self) {}
}

/// Stages run in order over interleaved samples, exposed as an [`AudioProcessor`]
/// so the engine can install the whole chain in its single processor slot.
pub struct DspChain {
    stages: Vec<Box<dyn DspStage>>,
    buf_a: Vec<f32>,
    buf_b: Vec<f32>,
}

impl std::fmt::Debug for DspChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Stages are `Box<dyn DspStage>`, which has no `Debug` bound; report
        // their count and the scratch buffer sizes instead of their contents.
        f.debug_struct("DspChain")
            .field("stages", &self.stages.len())
            .field("buf_a", &self.buf_a.len())
            .field("buf_b", &self.buf_b.len())
            .finish()
    }
}

impl DspChain {
    /// Creates a chain from `stages`, run in the order given.
    #[must_use]
    pub fn new(stages: Vec<Box<dyn DspStage>>) -> Self {
        Self {
            stages,
            buf_a: Vec::new(),
            buf_b: Vec::new(),
        }
    }

    /// Appends `stage` after the stages already in the chain.
    pub fn add(&mut self, stage: Box<dyn DspStage>) {
        self.stages.push(stage);
    }
}

impl AudioProcessor for DspChain {
    fn process(&mut self, samples: &mut [f32], format: StreamFormat) {
        if self.stages.is_empty() || samples.is_empty() {
            return;
        }
        let channels = usize::from(format.channels());
        if channels == 0 {
            return;
        }
        let input_frames = samples.len() / channels;
        if input_frames == 0 {
            return;
        }
        let input_len = input_frames * channels;
        if self.buf_a.len() < input_len * 2 {
            self.buf_a.resize(input_len * 2, 0.0);
        }
        if self.buf_b.len() < input_len * 2 {
            self.buf_b.resize(input_len * 2, 0.0);
        }

        // Take the stages out so the buffers can be borrowed freely while each
        // stage runs; they are put back before returning.
        let mut stages = std::mem::take(&mut self.stages);
        let mut current_len = input_len;
        let mut input_in_a = false;
        let mut written_frames = input_frames;
        for (index, stage) in stages.iter_mut().enumerate() {
            let stage_input_frames = current_len / channels;
            let capacity = current_len * 2;
            let dst_is_a = index == 0 || !input_in_a;
            if dst_is_a {
                if self.buf_a.len() < capacity {
                    self.buf_a.resize(capacity, 0.0);
                }
            } else if self.buf_b.len() < capacity {
                self.buf_b.resize(capacity, 0.0);
            }
            let returned = if index == 0 {
                stage.process(&samples[..current_len], &mut self.buf_a[..capacity], format)
            } else if input_in_a {
                stage.process(
                    &self.buf_a[..current_len],
                    &mut self.buf_b[..capacity],
                    format,
                )
            } else {
                stage.process(
                    &self.buf_b[..current_len],
                    &mut self.buf_a[..capacity],
                    format,
                )
            };
            written_frames = returned.clamp(stage_input_frames / 2, stage_input_frames * 2);
            current_len = written_frames * channels;
            input_in_a = dst_is_a;
        }
        self.stages = stages;

        // Clamp the final stage's output to the input frame count: truncate
        // when it produced more, silence-pad when it produced fewer.
        let copy_len = written_frames.min(input_frames) * channels;
        if input_in_a {
            samples[..copy_len].copy_from_slice(&self.buf_a[..copy_len]);
        } else {
            samples[..copy_len].copy_from_slice(&self.buf_b[..copy_len]);
        }
        if written_frames < input_frames {
            for sample in &mut samples[written_frames * channels..input_len] {
                *sample = 0.0;
            }
        }
    }

    fn reset(&mut self) {
        for stage in &mut self.stages {
            stage.reset();
        }
    }
}

/// Settings for a [`GainStage`], shared between whoever sets the gain (the UI
/// or the player applying a track's replay gain) and the audio path.
///
/// The gain is stored as milli-decibels in an atomic, so the stage can read the
/// current value on every block without locking.
#[derive(Debug, Clone, Default)]
pub struct GainStageHandle {
    gain_milli_db: Arc<AtomicI32>,
}

impl GainStageHandle {
    /// Creates a handle holding unity gain (0 dB).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the gain in decibels.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_gain_db(&self, db: f32) {
        self.gain_milli_db
            .store((db * 1000.0).round() as i32, Ordering::Relaxed);
    }

    /// Returns the current gain in decibels.
    #[must_use]
    pub fn gain_db(&self) -> f32 {
        self.gain_milli_db.load(Ordering::Relaxed) as f32 / 1000.0
    }
}

/// A constant gain stage: multiplies every sample by
/// `10^((gain_db + preamp_db) / 20)`, reading `gain_db` from its handle on every
/// block so a change takes effect without rebuilding the chain.
#[derive(Debug)]
pub struct GainStage {
    gain_milli_db: Arc<AtomicI32>,
    preamp_db: f32,
}

impl GainStage {
    /// Creates a stage reading its gain from `handle` and adding `preamp_db`.
    #[must_use]
    pub fn new(handle: &GainStageHandle, preamp_db: f32) -> Self {
        Self {
            gain_milli_db: Arc::clone(&handle.gain_milli_db),
            preamp_db,
        }
    }
}

impl DspStage for GainStage {
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize {
        let channels = usize::from(format.channels());
        if channels == 0 {
            return 0;
        }
        let gain_db = self.gain_milli_db.load(Ordering::Relaxed) as f32 / 1000.0;
        let factor = db_to_gain(gain_db + self.preamp_db);
        let written = input.len().min(output.len());
        for (out, sample) in output[..written].iter_mut().zip(&input[..written]) {
            *out = sample * factor;
        }
        written / channels
    }
}
