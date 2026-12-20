//! PCM stream description and sample buffers.

use crate::error::CoreError;
use crate::time::frames_to_duration;
use std::time::Duration;

/// Lowest sample rate the engine accepts, in hertz.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Highest sample rate the engine accepts, in hertz.
pub const MAX_SAMPLE_RATE: u32 = 384_000;
/// Highest channel count the engine accepts.
pub const MAX_CHANNELS: u16 = 8;

/// Description of a PCM stream produced by a decoder or consumed by an output device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StreamFormat {
    sample_rate: u32,
    channels: u16,
    frames: Option<u64>,
}

impl StreamFormat {
    /// Creates a format, rejecting sample rates outside
    /// [`MIN_SAMPLE_RATE`]..=[`MAX_SAMPLE_RATE`] and channel counts outside `1..=`[`MAX_CHANNELS`].
    pub fn new(sample_rate: u32, channels: u16) -> Result<Self, CoreError> {
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(CoreError::UnsupportedSampleRate { sample_rate });
        }
        if channels == 0 || channels > MAX_CHANNELS {
            return Err(CoreError::UnsupportedChannelCount { channels });
        }
        Ok(Self {
            sample_rate,
            channels,
            frames: None,
        })
    }

    /// Returns the sample rate in hertz.
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the number of interleaved channels.
    pub const fn channels(&self) -> u16 {
        self.channels
    }

    /// Returns the exact frame count when the source provides one.
    ///
    /// `None` means the length is unknown (live streams, some containers); callers must
    /// then rely on end-of-stream signalling instead of a duration.
    pub const fn frames(&self) -> Option<u64> {
        self.frames
    }

    /// Returns a copy of this format with the given exact frame count.
    #[must_use]
    pub const fn with_frames(mut self, frames: Option<u64>) -> Self {
        self.frames = frames;
        self
    }

    /// Returns the stream duration, or `None` when the frame count is unknown.
    pub fn duration(&self) -> Option<Duration> {
        self.frames
            .map(|frames| frames_to_duration(frames, self.sample_rate))
    }

    /// Returns the size in bytes of one frame of 32-bit float samples.
    pub const fn bytes_per_frame(&self) -> usize {
        self.channels as usize * size_of::<f32>()
    }
}

/// Interleaved 32-bit float PCM buffer.
///
/// The buffer owns its samples; the engine reuses instances across decode iterations
/// instead of allocating per iteration.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioBuffer {
    channels: u16,
    data: Vec<f32>,
}

impl AudioBuffer {
    /// Creates a zeroed buffer for `frames` frames of `channels` interleaved samples.
    ///
    /// # Panics
    ///
    /// Panics if `channels` is zero, because a buffer without channels cannot be
    /// indexed or mixed safely.
    pub fn new(channels: u16, frames: usize) -> Self {
        assert!(channels > 0, "AudioBuffer requires at least one channel");
        Self {
            channels,
            data: vec![0.0; frames * usize::from(channels)],
        }
    }

    /// Returns the number of interleaved channels.
    pub const fn channels(&self) -> u16 {
        self.channels
    }

    /// Returns the number of frames.
    pub fn frames(&self) -> usize {
        self.data.len() / usize::from(self.channels)
    }

    /// Returns `true` when the buffer holds no frames.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Returns all samples, interleaved.
    pub fn samples(&self) -> &[f32] {
        &self.data
    }

    /// Returns all samples, interleaved, for mutation.
    pub fn samples_mut(&mut self) -> &mut [f32] {
        &mut self.data
    }

    /// Returns the samples of one frame.
    ///
    /// # Panics
    ///
    /// Panics if `index` is not smaller than [`AudioBuffer::frames`].
    pub fn frame(&self, index: usize) -> &[f32] {
        let channels = usize::from(self.channels);
        &self.data[index * channels..(index + 1) * channels]
    }

    /// Returns the samples of one frame for mutation.
    ///
    /// # Panics
    ///
    /// Panics if `index` is not smaller than [`AudioBuffer::frames`].
    pub fn frame_mut(&mut self, index: usize) -> &mut [f32] {
        let channels = usize::from(self.channels);
        &mut self.data[index * channels..(index + 1) * channels]
    }

    /// Grows or shrinks the buffer to `frames` frames, zero-filling new samples.
    pub fn resize_frames(&mut self, frames: usize) {
        self.data.resize(frames * usize::from(self.channels), 0.0);
    }

    /// Zeroes every sample, keeping the allocation.
    pub fn clear(&mut self) {
        self.data.fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AudioBuffer, CoreError, MAX_CHANNELS, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, StreamFormat,
    };
    use std::time::Duration;

    #[test]
    fn format_accepts_supported_rates_and_channel_counts() {
        let format = StreamFormat::new(44_100, 2).expect("valid format");
        assert_eq!(format.sample_rate(), 44_100);
        assert_eq!(format.channels(), 2);
        assert_eq!(format.frames(), None);
        assert_eq!(format.duration(), None);
        assert_eq!(format.bytes_per_frame(), 8);
    }

    #[test]
    fn format_rejects_out_of_range_sample_rates() {
        for sample_rate in [0, MIN_SAMPLE_RATE - 1, MAX_SAMPLE_RATE + 1, u32::MAX] {
            assert_eq!(
                StreamFormat::new(sample_rate, 2),
                Err(CoreError::UnsupportedSampleRate { sample_rate })
            );
        }
    }

    #[test]
    fn format_rejects_out_of_range_channel_counts() {
        for channels in [0, MAX_CHANNELS + 1, u16::MAX] {
            assert_eq!(
                StreamFormat::new(48_000, channels),
                Err(CoreError::UnsupportedChannelCount { channels })
            );
        }
    }

    #[test]
    fn format_reports_duration_from_exact_frame_count() {
        let format = StreamFormat::new(44_100, 2)
            .expect("valid format")
            .with_frames(Some(44_100));
        assert_eq!(format.frames(), Some(44_100));
        assert_eq!(format.duration(), Some(Duration::from_secs(1)));
    }

    #[test]
    fn buffer_stores_interleaved_frames() {
        let mut buffer = AudioBuffer::new(2, 3);
        assert_eq!(buffer.channels(), 2);
        assert_eq!(buffer.frames(), 3);
        assert_eq!(buffer.samples().len(), 6);
        assert!(buffer.samples().iter().all(|sample| *sample == 0.0));

        buffer.frame_mut(1).copy_from_slice(&[0.5, -0.5]);
        assert_eq!(buffer.frame(1), &[0.5, -0.5]);
        assert_eq!(buffer.samples(), &[0.0, 0.0, 0.5, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn buffer_resize_keeps_channel_alignment_and_zero_fills() {
        let mut buffer = AudioBuffer::new(2, 2);
        buffer.samples_mut().copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);

        buffer.resize_frames(4);
        assert_eq!(buffer.frames(), 4);
        assert_eq!(buffer.samples(), &[1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 0.0, 0.0]);

        buffer.resize_frames(1);
        assert_eq!(buffer.frames(), 1);
        assert_eq!(buffer.samples(), &[1.0, 2.0]);
    }

    #[test]
    fn buffer_clear_zeroes_samples_without_changing_shape() {
        let mut buffer = AudioBuffer::new(2, 2);
        buffer.samples_mut().copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);
        buffer.clear();
        assert_eq!(buffer.frames(), 2);
        assert!(buffer.samples().iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn empty_buffer_reports_no_frames() {
        let buffer = AudioBuffer::new(2, 0);
        assert!(buffer.is_empty());
        assert_eq!(buffer.frames(), 0);
    }

    #[test]
    #[should_panic(expected = "at least one channel")]
    fn buffer_without_channels_panics() {
        let _ = AudioBuffer::new(0, 4);
    }
}
