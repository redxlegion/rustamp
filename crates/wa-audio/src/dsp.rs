//! Channel mixing and gain stages.
//!
//! Both operate on interleaved 32-bit float samples and are allocation-free.

use crate::error::AudioError;

/// A named multichannel layout, identified by its channel count.
///
/// Channel order is canonical: L, R, C, LFE, Ls, Rs, Lb, Rb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChannelLayout {
    /// A single channel: L.
    Mono,
    /// Two channels: L, R.
    Stereo,
    /// Four channels: L, R, Ls, Rs.
    Quad,
    /// Six channels: L, R, C, LFE, Ls, Rs.
    Surround51,
    /// Eight channels: L, R, C, LFE, Ls, Rs, Lb, Rb.
    Surround71,
}

impl ChannelLayout {
    /// Returns the layout for a channel count, or `None` for counts with no named layout.
    pub const fn from_channel_count(channels: u16) -> Option<Self> {
        match channels {
            1 => Some(Self::Mono),
            2 => Some(Self::Stereo),
            4 => Some(Self::Quad),
            6 => Some(Self::Surround51),
            8 => Some(Self::Surround71),
            _ => None,
        }
    }

    /// Returns the channel count for this layout.
    pub const fn channel_count(self) -> u16 {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
            Self::Quad => 4,
            Self::Surround51 => 6,
            Self::Surround71 => 8,
        }
    }
}

/// Canonical positions present in a layout of `count` channels.
///
/// Named layouts use their canonical presence (Quad is L, R, Ls, Rs, not L, R, C, LFE);
/// counts with no named layout (3, 5, 7) use the canonical prefix.
fn positions_for(count: u16) -> &'static [u8] {
    match count {
        1 => &[0],
        2 => &[0, 1],
        3 => &[0, 1, 2],
        4 => &[0, 1, 4, 5],
        5 => &[0, 1, 2, 3, 4],
        6 => &[0, 1, 2, 3, 4, 5],
        7 => &[0, 1, 2, 3, 4, 5, 6],
        8 => &[0, 1, 2, 3, 4, 5, 6, 7],
        _ => &[],
    }
}

/// The sample at canonical position `canonical` in an interleaved frame, if present.
fn canonical_value(frame: &[f32], positions: &[u8], canonical: u8) -> Option<f32> {
    positions
        .iter()
        .position(|&position| position == canonical)
        .map(|index| frame[index])
}

/// A validated conversion between two channel counts.
///
/// Any pair of counts in `1..=8` is supported: identity, downmixes to stereo (0.707
/// coefficients) or mono (mean of the non-LFE channels), and upmixes that duplicate the
/// front L/R into the surround and back channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelMix {
    source: u16,
    output: u16,
}

impl ChannelMix {
    /// Creates a conversion, rejecting channel counts outside `1..=8`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::UnsupportedChannelMix`] unless both counts are in `1..=8`.
    pub fn new(source: u16, output: u16) -> Result<Self, AudioError> {
        if (1..=8).contains(&source) && (1..=8).contains(&output) {
            Ok(Self { source, output })
        } else {
            Err(AudioError::UnsupportedChannelMix {
                source_channels: source,
                output_channels: output,
            })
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
        let source_channels = usize::from(self.source);
        let output_channels = usize::from(self.output);
        let frames = source.len() / source_channels;
        debug_assert!(output.len() >= frames * output_channels);

        if source_channels == output_channels {
            output[..frames * output_channels].copy_from_slice(&source[..frames * source_channels]);
            return frames;
        }

        let source_positions = positions_for(self.source);

        match self.output {
            // Downmix to mono: mean of all non-LFE channels present.
            1 => {
                let non_lfe = source_positions
                    .iter()
                    .filter(|&&position| position != 3)
                    .count();
                for frame_index in 0..frames {
                    let frame =
                        &source[frame_index * source_channels..(frame_index + 1) * source_channels];
                    let sum: f32 = frame
                        .iter()
                        .zip(source_positions)
                        .filter(|(_, position)| **position != 3)
                        .map(|(sample, _)| *sample)
                        .sum();
                    output[frame_index] = sum / non_lfe as f32;
                }
            }
            // Downmix to stereo: L + 0.707*C + 0.707*(Ls + Lb) and the mirrored
            // right channel; LFE is dropped. A mono source duplicates into both.
            2 => {
                if self.source == 1 {
                    for index in 0..frames {
                        output[index * 2] = source[index];
                        output[index * 2 + 1] = source[index];
                    }
                } else {
                    for frame_index in 0..frames {
                        let frame = &source
                            [frame_index * source_channels..(frame_index + 1) * source_channels];
                        let value = |canonical: u8| {
                            canonical_value(frame, source_positions, canonical).unwrap_or(0.0)
                        };
                        output[frame_index * 2] =
                            value(0) + 0.707 * value(2) + 0.707 * (value(4) + value(6));
                        output[frame_index * 2 + 1] =
                            value(1) + 0.707 * value(2) + 0.707 * (value(5) + value(7));
                    }
                }
            }
            // All other targets: map by canonical position. Channels present in the
            // source but not the target are dropped; target channels missing from the
            // source get 0.0, except surrounds and backs, which duplicate the front
            // L/R at gain 1.0 (and a missing R duplicates L from a mono source).
            _ => {
                let output_positions = positions_for(self.output);
                for frame_index in 0..frames {
                    let frame =
                        &source[frame_index * source_channels..(frame_index + 1) * source_channels];
                    for (index, &canonical) in output_positions.iter().enumerate() {
                        output[frame_index * output_channels + index] =
                            match canonical_value(frame, source_positions, canonical) {
                                Some(sample) => sample,
                                None => match canonical {
                                    // Ls, Lb duplicate L; Rs, Rb duplicate R.
                                    4 | 6 => {
                                        canonical_value(frame, source_positions, 0).unwrap_or(0.0)
                                    }
                                    5 | 7 => canonical_value(frame, source_positions, 1)
                                        .or_else(|| canonical_value(frame, source_positions, 0))
                                        .unwrap_or(0.0),
                                    // R from a mono source duplicates L.
                                    1 => canonical_value(frame, source_positions, 0).unwrap_or(0.0),
                                    // C, LFE and L get 0.0 when absent from the source.
                                    _ => 0.0,
                                },
                            };
                    }
                }
            }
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
            ChannelMix::new(0, 2),
            Err(AudioError::UnsupportedChannelMix {
                source_channels: 0,
                output_channels: 2
            })
        ));
        assert!(matches!(
            ChannelMix::new(2, 9),
            Err(AudioError::UnsupportedChannelMix {
                source_channels: 2,
                output_channels: 9
            })
        ));
        // Every pair in 1..=8 is accepted, including multichannel layouts.
        assert!(ChannelMix::new(5, 2).is_ok());
        assert!(ChannelMix::new(2, 6).is_ok());
        assert!(ChannelMix::new(8, 4).is_ok());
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
