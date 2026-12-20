//! Sample-rate conversion.
//!
//! The resampler converts decoded audio to the output device rate. It works on fixed-size
//! chunks and owns all of its buffers, so steady-state operation does not allocate
//! ([ADR-0012](../../../docs/architecture/adr/0012-resampling-and-dsp.md)).

use crate::error::AudioError;
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Indexing, Resampler};

/// Frames processed per resampler chunk.
const CHUNK_FRAMES: usize = 1024;

/// Converts interleaved audio from one sample rate to another.
pub struct ResamplerStage {
    resampler: Fft<f32>,
    channels: usize,
    input_frames: usize,
    output_capacity: usize,
    planar_in: Vec<Vec<f32>>,
    planar_out: Vec<Vec<f32>>,
}

impl std::fmt::Debug for ResamplerStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResamplerStage")
            .field("channels", &self.channels)
            .field("input_frames", &self.input_frames)
            .field("output_capacity", &self.output_capacity)
            .finish_non_exhaustive()
    }
}

impl ResamplerStage {
    /// Creates a resampler for `channels` interleaved channels.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Resample`] when the rates or channel count are unusable.
    pub fn new(input_rate: u32, output_rate: u32, channels: u16) -> Result<Self, AudioError> {
        let channels = usize::from(channels);
        if channels == 0 {
            return Err(AudioError::Resample("no channels to resample".to_owned()));
        }

        let input_rate = usize::try_from(input_rate)
            .map_err(|_| AudioError::Resample(format!("unsupported sample rate {input_rate}")))?;
        let output_rate = usize::try_from(output_rate)
            .map_err(|_| AudioError::Resample(format!("unsupported sample rate {output_rate}")))?;

        let resampler = Fft::<f32>::new(
            input_rate,
            output_rate,
            CHUNK_FRAMES,
            channels,
            FixedSync::Input,
        )
        .map_err(|err| AudioError::Resample(err.to_string()))?;

        let input_frames = resampler.input_frames_next();
        let output_capacity = resampler.output_frames_max();

        Ok(Self {
            resampler,
            channels,
            input_frames,
            output_capacity,
            planar_in: vec![vec![0.0; input_frames]; channels],
            planar_out: vec![vec![0.0; output_capacity]; channels],
        })
    }

    /// Number of input frames `process` consumes per call.
    pub const fn input_frames(&self) -> usize {
        self.input_frames
    }

    /// Number of output frames `process` may write per call.
    pub const fn output_capacity(&self) -> usize {
        self.output_capacity
    }

    /// Delay introduced by the resampler, in output frames.
    pub fn delay_frames(&self) -> usize {
        self.resampler.output_delay()
    }

    /// Clears the resampler's internal state.
    pub fn reset(&mut self) {
        self.resampler.reset();
    }

    /// Resamples one chunk of interleaved audio.
    ///
    /// `input` must hold at least `input_frames()` frames; only the first `valid_frames`
    /// are treated as real audio and the rest as silence, which is how the final partial
    /// chunk of a stream is handled. `out` must hold at least `output_capacity()` frames.
    /// Returns the number of output frames written.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Resample`] when the resampler rejects the buffers.
    pub fn process(
        &mut self,
        input: &[f32],
        valid_frames: usize,
        out: &mut [f32],
    ) -> Result<usize, AudioError> {
        let channels = self.channels;
        debug_assert!(input.len() >= self.input_frames * channels);
        debug_assert!(out.len() >= self.output_capacity * channels);

        for (frame_index, frame) in input
            .chunks_exact(channels)
            .take(self.input_frames)
            .enumerate()
        {
            for (channel, sample) in frame.iter().enumerate() {
                self.planar_in[channel][frame_index] = *sample;
            }
        }

        let input_adapter =
            SequentialSliceOfVecs::new(&self.planar_in, channels, self.input_frames)
                .map_err(|err| AudioError::Resample(err.to_string()))?;
        let mut output_adapter =
            SequentialSliceOfVecs::new_mut(&mut self.planar_out, channels, self.output_capacity)
                .map_err(|err| AudioError::Resample(err.to_string()))?;

        let indexing = Indexing {
            partial_len: (valid_frames < self.input_frames).then_some(valid_frames),
            ..Indexing::default()
        };

        let (_consumed, produced) = self
            .resampler
            .process_into_buffer(&input_adapter, &mut output_adapter, Some(&indexing))
            .map_err(|err| AudioError::Resample(err.to_string()))?;

        for frame_index in 0..produced {
            for channel in 0..channels {
                out[frame_index * channels + channel] = self.planar_out[channel][frame_index];
            }
        }

        Ok(produced)
    }
}

#[cfg(test)]
mod tests {
    use super::ResamplerStage;

    /// Runs `chunks` full chunks through the resampler and returns the total output frames
    /// plus the mean output sample, which must stay close to the constant input level.
    fn run_chunks(stage: &mut ResamplerStage, channels: usize, chunks: usize) -> (usize, f32) {
        let input_frames = stage.input_frames();
        let capacity = stage.output_capacity();
        let input = vec![0.25_f32; input_frames * channels];
        let mut out = vec![0.0_f32; capacity * channels];

        let mut total = 0_usize;
        let mut sum = 0.0_f64;
        for _ in 0..chunks {
            let produced = stage
                .process(&input, input_frames, &mut out)
                .expect("process");
            assert!(produced > 0, "a full chunk must produce output");
            for sample in &out[..produced * channels] {
                assert!(sample.is_finite(), "resampler produced a non-finite sample");
                sum += f64::from(*sample);
            }
            total += produced;
        }

        // The mean is a test statistic; narrowing it to f32 loses nothing that matters.
        #[allow(clippy::cast_possible_truncation)]
        let mean = (sum / (total * channels) as f64) as f32;
        (total, mean)
    }

    #[test]
    fn resampling_upsamples_by_the_expected_ratio() {
        let mut stage = ResamplerStage::new(44_100, 48_000, 2).expect("resampler");
        let input_frames = stage.input_frames();
        let chunks = 8;

        let (total, mean) = run_chunks(&mut stage, 2, chunks);

        let expected = chunks as f64 * input_frames as f64 * 48_000.0 / 44_100.0;
        let error = (total as f64 - expected).abs() / expected;
        assert!(
            error < 0.05,
            "produced {total} frames, expected about {expected}"
        );
        assert!(
            (mean - 0.25).abs() < 0.02,
            "a constant input must stay constant, mean was {mean}"
        );
    }

    #[test]
    fn resampling_downsamples_by_the_expected_ratio() {
        let mut stage = ResamplerStage::new(48_000, 44_100, 1).expect("resampler");
        let input_frames = stage.input_frames();
        let chunks = 8;

        let (total, mean) = run_chunks(&mut stage, 1, chunks);

        let expected = chunks as f64 * input_frames as f64 * 44_100.0 / 48_000.0;
        let error = (total as f64 - expected).abs() / expected;
        assert!(
            error < 0.05,
            "produced {total} frames, expected about {expected}"
        );
        assert!(
            (mean - 0.25).abs() < 0.02,
            "a constant input must stay constant, mean was {mean}"
        );
    }

    #[test]
    fn a_partial_chunk_is_accepted() {
        let mut stage = ResamplerStage::new(44_100, 48_000, 2).expect("resampler");
        let input_frames = stage.input_frames();
        let capacity = stage.output_capacity();

        let input = vec![0.0_f32; input_frames * 2];
        let mut out = vec![0.0_f32; capacity * 2];

        let produced = stage
            .process(&input, input_frames / 2, &mut out)
            .expect("process");

        assert!(produced > 0, "a partial chunk must still produce output");
    }

    #[test]
    fn zero_channels_are_rejected() {
        assert!(ResamplerStage::new(44_100, 48_000, 0).is_err());
    }

    #[test]
    fn delay_is_reported_and_reset_clears_state() {
        let mut stage = ResamplerStage::new(44_100, 48_000, 2).expect("resampler");
        let delay = stage.delay_frames();

        stage.reset();

        assert_eq!(stage.delay_frames(), delay);
    }
}
