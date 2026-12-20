//! One playback session: a decoder plus the stages that adapt it to the output format.

use crate::dsp::{ChannelMix, Gain};
use crate::error::AudioError;
use crate::resample::ResamplerStage;
use wa_codec::{Decoder, SeekMode};
use wa_core::StreamFormat;

/// Frames staged between the decoder and the resampler.
const SOURCE_CHUNK_FRAMES: usize = 4_096;

/// A staging buffer of interleaved samples with a read position.
struct Staging {
    buf: Vec<f32>,
    pos: usize,
    len: usize,
}

impl Staging {
    fn new(capacity_samples: usize) -> Self {
        Self {
            buf: vec![0.0; capacity_samples.max(1)],
            pos: 0,
            len: 0,
        }
    }

    fn frames(&self, channels: usize) -> usize {
        (self.len - self.pos) / channels
    }

    fn clear(&mut self) {
        self.pos = 0;
        self.len = 0;
    }

    /// Moves unread samples to the front so new samples can be appended.
    fn compact(&mut self) {
        if self.pos > 0 {
            self.buf.copy_within(self.pos..self.len, 0);
            self.len -= self.pos;
            self.pos = 0;
        }
    }
}

/// A decoder and the stages that turn its output into the output format.
///
/// The session owns every buffer it uses; steady-state production performs no allocation.
pub struct Session {
    decoder: Box<dyn Decoder>,
    source_format: StreamFormat,
    output_format: StreamFormat,
    mix: ChannelMix,
    resampler: Option<ResamplerStage>,
    source: Staging,
    stage: Staging,
    eof: bool,
    flushed: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("source_format", &self.source_format)
            .field("output_format", &self.output_format)
            .field("eof", &self.eof)
            .field("flushed", &self.flushed)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Creates a session for `decoder`, positioned at `start_frame`.
    ///
    /// # Errors
    ///
    /// Returns an error when the channel counts cannot be converted, when a resampler
    /// cannot be created, or when the initial seek fails.
    pub fn new(
        mut decoder: Box<dyn Decoder>,
        output_format: StreamFormat,
        start_frame: u64,
    ) -> Result<Self, AudioError> {
        let source_format = decoder.format();
        let mix = ChannelMix::new(source_format.channels(), output_format.channels())?;

        let resampler = if source_format.sample_rate() == output_format.sample_rate() {
            None
        } else {
            Some(ResamplerStage::new(
                source_format.sample_rate(),
                output_format.sample_rate(),
                source_format.channels(),
            )?)
        };

        let source_channels = usize::from(source_format.channels());
        let source_capacity = resampler
            .as_ref()
            .map_or(SOURCE_CHUNK_FRAMES, ResamplerStage::input_frames)
            .max(SOURCE_CHUNK_FRAMES)
            * source_channels;
        let stage_capacity = resampler
            .as_ref()
            .map_or(SOURCE_CHUNK_FRAMES, ResamplerStage::output_capacity)
            * source_channels;

        if start_frame > 0 {
            decoder.seek(start_frame, SeekMode::Accurate)?;
        }

        Ok(Self {
            decoder,
            source_format,
            output_format,
            mix,
            resampler,
            source: Staging::new(source_capacity),
            stage: Staging::new(stage_capacity),
            eof: false,
            flushed: false,
        })
    }

    /// Format produced by the decoder.
    pub const fn source_format(&self) -> StreamFormat {
        self.source_format
    }

    /// Format expected by the output device.
    pub const fn output_format(&self) -> StreamFormat {
        self.output_format
    }

    /// Delay introduced by the resampler, in output frames.
    pub fn delay_frames(&self) -> u64 {
        self.resampler
            .as_ref()
            .map_or(0, |resampler| resampler.delay_frames() as u64)
    }

    /// Returns `true` once the stream has been fully produced.
    pub fn is_finished(&self) -> bool {
        let channels = usize::from(self.source_format.channels());
        self.eof && self.flushed && self.stage.frames(channels) == 0
    }

    /// Moves the read position to `frame` and returns the position reached.
    ///
    /// # Errors
    ///
    /// Returns an error when the decoder cannot seek.
    pub fn seek(&mut self, frame: u64) -> Result<u64, AudioError> {
        let position = self.decoder.seek(frame, SeekMode::Accurate)?;
        self.source.clear();
        self.stage.clear();
        if let Some(resampler) = self.resampler.as_mut() {
            resampler.reset();
        }
        self.eof = false;
        self.flushed = false;
        Ok(position)
    }

    /// Produces up to `out.len() / channels` frames into `out`.
    ///
    /// Returns the number of frames written; `0` means the stream is finished.
    ///
    /// # Errors
    ///
    /// Returns an error when the decoder or the resampler fails.
    pub fn produce(&mut self, out: &mut [f32], gain: Gain) -> Result<usize, AudioError> {
        let out_channels = usize::from(self.output_format.channels());
        let source_channels = usize::from(self.source_format.channels());
        let max_frames = out.len() / out_channels;
        if max_frames == 0 {
            return Ok(0);
        }

        let mut written = 0;
        while written < max_frames {
            if self.stage.frames(source_channels) == 0 {
                if self.is_finished() {
                    break;
                }
                self.advance()?;
                if self.stage.frames(source_channels) == 0 {
                    break;
                }
            }

            let available = self.stage.frames(source_channels);
            let take = available.min(max_frames - written);
            let samples = take * source_channels;

            {
                let source = &self.stage.buf[self.stage.pos..self.stage.pos + samples];
                let destination = &mut out[written * out_channels..(written + take) * out_channels];
                self.mix.apply(source, destination);
                gain.apply(destination, out_channels);
            }

            self.stage.pos += samples;
            written += take;
        }

        Ok(written)
    }

    /// Fills the stage with the next chunk of audio.
    fn advance(&mut self) -> Result<(), AudioError> {
        self.stage.clear();
        let channels = usize::from(self.source_format.channels());

        if self.resampler.is_none() {
            self.fill_source(SOURCE_CHUNK_FRAMES)?;
            let available = self.source.frames(channels);
            if available == 0 {
                self.flushed = true;
                return Ok(());
            }

            let capacity_frames = self.stage.buf.len() / channels;
            let take = available.min(capacity_frames);
            let samples = take * channels;
            self.stage.buf[..samples]
                .copy_from_slice(&self.source.buf[self.source.pos..self.source.pos + samples]);
            self.source.pos += samples;
            if self.source.pos == self.source.len {
                self.source.clear();
            }
            self.stage.pos = 0;
            self.stage.len = samples;

            if self.eof && self.source.frames(channels) == 0 {
                self.flushed = true;
            }
            return Ok(());
        }

        let needed = self
            .resampler
            .as_ref()
            .map_or(SOURCE_CHUNK_FRAMES, ResamplerStage::input_frames);
        self.fill_source(needed)?;

        let valid = self.source.frames(channels).min(needed);
        if valid == 0 {
            self.flushed = true;
            return Ok(());
        }

        self.source.compact();
        let chunk_samples = needed * channels;
        for sample in &mut self.source.buf[valid * channels..chunk_samples] {
            *sample = 0.0;
        }

        let produced = {
            let Self {
                resampler,
                source,
                stage,
                ..
            } = self;
            let resampler = resampler.as_mut().expect("resampler checked above");
            resampler.process(&source.buf[..chunk_samples], valid, &mut stage.buf)?
        };

        self.source.pos = chunk_samples.min(self.source.len);
        if self.source.pos == self.source.len {
            self.source.clear();
        }
        self.stage.pos = 0;
        self.stage.len = produced * channels;

        if self.eof && self.source.frames(channels) == 0 {
            self.flushed = true;
        }

        Ok(())
    }

    /// Reads from the decoder until at least `min_frames` frames are staged or the stream ends.
    fn fill_source(&mut self, min_frames: usize) -> Result<(), AudioError> {
        let channels = usize::from(self.source_format.channels());

        while self.source.frames(channels) < min_frames && !self.eof {
            self.source.compact();
            let room_samples = self.source.buf.len() - self.source.len;
            let room_frames = room_samples / channels;
            if room_frames == 0 {
                break;
            }

            let read = self.decoder.read(
                &mut self.source.buf[self.source.len..self.source.len + room_frames * channels],
            )?;
            if read == 0 {
                self.eof = true;
                break;
            }
            self.source.len += read * channels;
        }

        Ok(())
    }
}
