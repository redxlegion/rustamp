//! WSOLA (Waveform Similarity Overlap-Add) time-stretch.
//!
//! The stage changes the playback speed of a stream while preserving pitch:
//! it takes windows of `WINDOW` frames from the input, aligns each window
//! with the previous one by waveform similarity, and overlap-adds them into
//! the output at a hop that scales with the speed. Speed `s` means the
//! output holds `input_frames / s` frames.

use thiserror::Error;

/// Window length in frames.
pub const WINDOW: usize = 1_024;
/// Input hop in frames (75% overlap with `WINDOW`).
pub const INPUT_HOP: usize = 256;
/// Search range in frames on either side of the nominal position.
pub const SEARCH: usize = 256;

/// Why a `WsolaStage` could not be created.
#[derive(Debug, Error)]
pub enum WsolaError {
    /// Speed outside the supported 0.5×–2.0× range.
    #[error("speed {speed} is outside the supported range 0.5..=2.0")]
    InvalidSpeed {
        /// The rejected speed.
        speed: f32,
    },
    /// Zero channels.
    #[error("channel count must be at least 1")]
    InvalidChannels,
}

/// A WSOLA time-stretch stage.
///
/// The stage runs on the decode thread, so it may allocate while a window is
/// searched; the real-time callback never touches it. Output is held back by
/// `WINDOW` frames so the first windows can accumulate before draining.
///
/// The last input window shorter than `WINDOW` frames is dropped when the
/// stream ends, so a track loses up to `WINDOW - 1` input frames (~23 ms at
/// 44.1 kHz) of its tail.
#[derive(Debug)]
pub struct WsolaStage {
    speed: f32,
    channels: usize,
    input_hop: usize,
    output_hop: usize,
    /// Overlap-add normalisation: `WINDOW / (2 * output_hop)`.
    cola_sum: f32,
    /// Hann window of `WINDOW` points.
    window: Vec<f32>,
    /// Input frames not yet consumed, interleaved.
    input: Vec<f32>,
    /// Absolute input frame index of `input[0]`.
    input_base: usize,
    /// Nominal absolute input frame index of the next window.
    next_nominal: usize,
    /// Absolute input frame index of the previously accepted window.
    prev_window_start: Option<usize>,
    /// Overlap-add accumulator, interleaved, indexed by absolute output frame.
    output: Vec<f32>,
    /// Absolute output frame index of `output[0]`.
    output_base: usize,
    /// Next absolute output frame index to drain into the caller.
    drain_pos: usize,
    /// Next absolute output frame index to write a window into.
    out_pos: usize,
}

impl WsolaStage {
    /// Creates a stage for `speed` (0.5×–2.0×) and `channels` channels.
    ///
    /// # Errors
    ///
    /// Returns [`WsolaError::InvalidSpeed`] when `speed` is outside
    /// `0.5..=2.0` and [`WsolaError::InvalidChannels`] when `channels == 0`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(speed: f32, channels: u16) -> Result<Self, WsolaError> {
        if !(0.5..=2.0).contains(&speed) {
            return Err(WsolaError::InvalidSpeed { speed });
        }
        if channels == 0 {
            return Err(WsolaError::InvalidChannels);
        }
        let mut window = vec![0.0_f32; WINDOW];
        crate::analyser::hann_window(&mut window);
        let output_hop = (INPUT_HOP as f32 / speed).round() as usize;
        Ok(Self {
            speed,
            channels: usize::from(channels),
            input_hop: INPUT_HOP,
            output_hop,
            cola_sum: WINDOW as f32 / (2.0 * output_hop as f32),
            window,
            input: Vec::new(),
            input_base: 0,
            next_nominal: 0,
            prev_window_start: None,
            output: Vec::new(),
            output_base: 0,
            drain_pos: 0,
            out_pos: 0,
        })
    }

    /// Speed of the stage.
    pub const fn speed(&self) -> f32 {
        self.speed
    }

    /// Output delay in output frames: the first `WINDOW` output frames are
    /// held back while windows accumulate.
    pub const fn delay_frames(&self) -> u64 {
        WINDOW as u64
    }

    /// Consumes `input` and writes as many complete output frames as fit in
    /// `output`, returning the number of frames written.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> usize {
        self.input.extend_from_slice(input);
        let mut written = 0;
        while self.input_frames() >= WINDOW + SEARCH {
            if !self.emit_window() {
                break;
            }
            written += self.drain(output, written, false);
            if written * self.channels >= output.len() {
                break;
            }
        }
        written
    }

    /// Drains everything still buffered, including the final partial input
    /// window. Returns the number of output frames written.
    pub fn flush(&mut self, output: &mut [f32]) -> usize {
        let mut written = 0;
        while self.input_frames() >= WINDOW {
            if !self.emit_window() {
                break;
            }
            written += self.drain(output, written, false);
            if written * self.channels >= output.len() {
                break;
            }
        }
        // Drain the remaining accumulator (all frames), ignoring the
        // hold-back.
        written += self.drain(output, written, true);
        written
    }

    /// Resets the stage, discarding buffered input and output.
    pub fn reset(&mut self) {
        self.input.clear();
        self.input_base = 0;
        self.next_nominal = 0;
        self.prev_window_start = None;
        self.output.clear();
        self.output_base = 0;
        self.drain_pos = 0;
        self.out_pos = 0;
    }

    fn input_frames(&self) -> usize {
        self.input.len() / self.channels
    }

    /// Emits one window: aligns it with the previous window, overlap-adds
    /// it into the accumulator, and advances the positions. Returns `false`
    /// when there is not enough input buffered for a full window.
    fn emit_window(&mut self) -> bool {
        let delta = self.best_delta();
        let start = self.next_nominal.cast_signed() + delta;
        if start < 0 {
            return false;
        }
        let start = start.cast_unsigned();
        if start + WINDOW > self.input_base + self.input_frames() {
            return false;
        }
        let needed = (self.out_pos + WINDOW) * self.channels;
        if self.output.len() < needed {
            self.output.resize(needed, 0.0);
        }
        for offset in 0..WINDOW {
            let input_index = (start - self.input_base + offset) * self.channels;
            let output_index = (self.out_pos - self.output_base + offset) * self.channels;
            for channel in 0..self.channels {
                self.output[output_index + channel] +=
                    self.input[input_index + channel] * self.window[offset];
            }
        }
        self.prev_window_start = Some(start);
        self.next_nominal += self.input_hop;
        self.out_pos += self.output_hop;
        // Drop input frames that no future window can reference: the next
        // nominal position minus the search margin.
        let keep_from = self.next_nominal.saturating_sub(SEARCH);
        if keep_from > self.input_base {
            let drop = (keep_from - self.input_base) * self.channels;
            self.input.drain(..drop);
            self.input_base = keep_from;
        }
        true
    }

    /// Finds the alignment offset (in frames, `-SEARCH..=SEARCH`) that best
    /// matches the tail of the previously accepted window. Returns 0 when
    /// there is no previous window.
    fn best_delta(&self) -> isize {
        let Some(prev_start) = self.prev_window_start else {
            return 0;
        };
        // Align the head of the new window with the tail of the previous
        // one over the output-domain overlap (WINDOW - output_hop frames).
        let overlap = WINDOW - self.output_hop;
        let ref_start = prev_start + self.output_hop;
        if ref_start < self.input_base
            || ref_start + overlap > self.input_base + self.input_frames()
        {
            return 0;
        }
        let mut scores: Vec<(isize, f32)> = Vec::with_capacity(2 * SEARCH + 1);
        for delta in -SEARCH.cast_signed()..=SEARCH.cast_signed() {
            let candidate = self.next_nominal.cast_signed() + delta;
            if candidate < 0
                || candidate.cast_unsigned() + WINDOW > self.input_base + self.input_frames()
            {
                continue;
            }
            scores.push((
                delta,
                self.similarity(ref_start, candidate.cast_unsigned(), overlap),
            ));
        }
        let Some((_, best_score)) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            return 0;
        };
        // Among near-optimal alignments prefer the smallest |delta|: for
        // periodic signals several alignments score equally, and picking a
        // far one creates a phase discontinuity when overlap-adding.
        scores
            .iter()
            .filter(|(_, score)| *score >= best_score - 0.02)
            .min_by_key(|(delta, _)| delta.abs())
            .map_or(0, |(delta, _)| *delta)
    }

    /// Normalised cross-correlation between the input segment at
    /// `ref_start` and the input segment at `candidate`, over `overlap`
    /// frames, summed across channels.
    fn similarity(&self, ref_start: usize, candidate: usize, overlap: usize) -> f32 {
        let mut dot = 0.0f32;
        let mut ref_energy = 0.0f32;
        let mut cand_energy = 0.0f32;
        for offset in 0..overlap {
            for channel in 0..self.channels {
                let reference =
                    self.input[(ref_start - self.input_base + offset) * self.channels + channel];
                let value =
                    self.input[(candidate - self.input_base + offset) * self.channels + channel];
                dot += reference * value;
                ref_energy += reference * reference;
                cand_energy += value * value;
            }
        }
        if ref_energy <= 0.0 || cand_energy <= 0.0 {
            return 0.0;
        }
        dot / (ref_energy * cand_energy).sqrt()
    }

    /// Drains accumulator frames up to `out_pos` into `output`, starting at
    /// `written` frames. Returns the number of frames written. When
    /// `ignore_hold_back` is set, the `WINDOW` hold-back is skipped.
    fn drain(&mut self, output: &mut [f32], written: usize, ignore_hold_back: bool) -> usize {
        if !ignore_hold_back && self.out_pos < WINDOW {
            return 0;
        }
        let mut frames = 0;
        let mut index = written * self.channels;
        while index + self.channels <= output.len() && self.drain_pos < self.out_pos {
            let frame = self.drain_pos;
            if frame >= self.output_base {
                let base = (frame - self.output_base) * self.channels;
                for channel in 0..self.channels {
                    if let Some(value) = self.output.get(base + channel) {
                        output[index + channel] = value / self.cola_sum;
                    }
                }
            }
            self.drain_pos += 1;
            index += self.channels;
            frames += 1;
        }
        // Drop drained accumulator frames.
        if self.drain_pos > self.output_base {
            let drop = (self.drain_pos - self.output_base) * self.channels;
            if drop <= self.output.len() {
                self.output.drain(..drop);
                self.output_base = self.drain_pos;
            }
        }
        frames
    }
}
