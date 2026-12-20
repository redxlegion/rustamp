//! Channel mixing and gain stages.
//!
//! Both operate on interleaved 32-bit float samples and are allocation-free.

use crate::error::AudioError;

/// A validated conversion between two channel counts.
///
/// Only the conversions a desktop player needs are supported: identity, mono to stereo
/// (duplication) and stereo to mono (averaging).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelMix {
    source: usize,
    output: usize,
}

impl ChannelMix {
    /// Creates a conversion, rejecting channel counts that cannot be converted.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::UnsupportedChannelMix`] unless the conversion is one of
    /// 1→1, 2→2, 1→2 or 2→1.
    pub fn new(source: u16, output: u16) -> Result<Self, AudioError> {
        match (source, output) {
            (1 | 2, 1 | 2) => Ok(Self {
                source: usize::from(source),
                output: usize::from(output),
            }),
            _ => Err(AudioError::UnsupportedChannelMix {
                source_channels: source,
                output_channels: output,
            }),
        }
    }

    /// Returns `true` when no conversion is needed.
    pub const fn is_identity(&self) -> bool {
        self.source == self.output
    }

    /// Converts `source` into `output`, returning the number of frames written.
    ///
    /// `source` must hold whole frames of `self.source` channels and `output` must have room
    /// for the same number of frames of `self.output` channels.
    pub fn apply(&self, source: &[f32], output: &mut [f32]) -> usize {
        let frames = source.len() / self.source;
        debug_assert!(output.len() >= frames * self.output);

        match (self.source, self.output) {
            (1, 1) | (2, 2) => {
                output[..frames * self.output].copy_from_slice(&source[..frames * self.source]);
            }
            (1, 2) => {
                for (index, sample) in source.iter().take(frames).enumerate() {
                    output[index * 2] = *sample;
                    output[index * 2 + 1] = *sample;
                }
            }
            (2, 1) => {
                for index in 0..frames {
                    output[index] = f32::midpoint(source[index * 2], source[index * 2 + 1]);
                }
            }
            // `new` rejects every other combination.
            _ => unreachable!("unsupported channel mix"),
        }

        frames
    }
}

/// Volume and balance applied to output samples.
///
/// Balance follows the classic Winamp behaviour: panning left attenuates the right channel
/// and vice versa, without any gain increase on the remaining channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gain {
    volume: f32,
    left: f32,
    right: f32,
}

impl Gain {
    /// Creates a gain stage from a volume and a balance in `-1.0..=1.0`.
    pub fn new(volume: f32, pan: f32) -> Self {
        let volume = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, 1.0)
        };
        let pan = if pan.is_nan() {
            0.0
        } else {
            pan.clamp(-1.0, 1.0)
        };
        Self {
            volume,
            left: volume * (1.0 - pan.max(0.0)),
            right: volume * (1.0 + pan.min(0.0)),
        }
    }

    /// Applies the gain in place.
    pub fn apply(&self, samples: &mut [f32], channels: usize) {
        if channels == 2 {
            for frame in samples.as_chunks_mut::<2>().0 {
                frame[0] *= self.left;
                frame[1] *= self.right;
            }
        } else {
            for sample in samples {
                *sample *= self.volume;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ChannelMix, Gain};
    use crate::error::AudioError;

    #[test]
    fn identity_mix_copies_samples() {
        let mix = ChannelMix::new(2, 2).expect("supported");
        assert!(mix.is_identity());

        let source = [0.1, 0.2, 0.3, 0.4];
        let mut output = [0.0_f32; 4];
        assert_eq!(mix.apply(&source, &mut output), 2);
        assert_eq!(output, source);
    }

    #[test]
    fn mono_to_stereo_duplicates() {
        let mix = ChannelMix::new(1, 2).expect("supported");
        let mut output = [0.0_f32; 4];

        assert_eq!(mix.apply(&[0.5, -0.5], &mut output), 2);
        assert_eq!(output, [0.5, 0.5, -0.5, -0.5]);
    }

    #[test]
    fn stereo_to_mono_averages() {
        let mix = ChannelMix::new(2, 1).expect("supported");
        let mut output = [0.0_f32; 2];

        assert_eq!(mix.apply(&[1.0, 0.0, -1.0, 1.0], &mut output), 2);
        assert_eq!(output, [0.5, 0.0]);
    }

    #[test]
    fn unsupported_conversions_are_rejected() {
        assert!(matches!(
            ChannelMix::new(5, 2),
            Err(AudioError::UnsupportedChannelMix {
                source_channels: 5,
                output_channels: 2
            })
        ));
        assert!(ChannelMix::new(2, 6).is_err());
    }

    #[test]
    fn gain_scales_stereo_and_mono() {
        let gain = Gain::new(0.5, 0.0);

        let mut stereo = [1.0_f32, -1.0];
        gain.apply(&mut stereo, 2);
        assert_eq!(stereo, [0.5, -0.5]);

        let mut mono = [1.0_f32];
        gain.apply(&mut mono, 1);
        assert_eq!(mono, [0.5]);
    }

    #[test]
    fn panning_left_attenuates_the_right_channel() {
        let gain = Gain::new(1.0, -1.0);

        let mut samples = [1.0_f32, 1.0];
        gain.apply(&mut samples, 2);

        assert_eq!(samples, [1.0, 0.0]);
    }

    #[test]
    fn panning_right_attenuates_the_left_channel() {
        let gain = Gain::new(1.0, 1.0);

        let mut samples = [1.0_f32, 1.0];
        gain.apply(&mut samples, 2);

        assert_eq!(samples, [0.0, 1.0]);
    }

    #[test]
    fn gain_clamps_and_rejects_nan() {
        let gain = Gain::new(2.0, f32::NAN);

        let mut samples = [1.0_f32, 1.0];
        gain.apply(&mut samples, 2);

        assert_eq!(samples, [1.0, 1.0]);
    }
}
