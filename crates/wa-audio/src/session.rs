//! One playback session: a decoder plus the stages that adapt it to the output format.

use crate::dsp::{ChannelMix, Gain};
use crate::error::AudioError;
use crate::resample::ResamplerStage;
use wa_codec::{Decoder, SeekMode};
use wa_core::StreamFormat;
use wa_dsp::{WsolaError, WsolaStage};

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
    /// Playback speed; 1.0 means no time-stretch stage.
    speed: f32,
    /// Time-stretch stage between the source staging and the resampler.
    wsola: Option<WsolaStage>,
    /// Stretched frames waiting for the resampler (or the direct copy).
    stretched: Staging,
    /// `true` once the WSOLA stage has drained its tail at end of stream.
    wsola_flushed: bool,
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
    /// Creates a session for `decoder`, positioned at `start_frame`, playing at
    /// `speed` (0.5×–2.0×; 1.0 skips the time-stretch stage).
    ///
    /// # Errors
    ///
    /// Returns an error when the channel counts cannot be converted, when a resampler
    /// cannot be created, when `speed` is outside 0.5×–2.0×, or when the initial
    /// seek fails.
    #[allow(clippy::float_cmp)]
    pub fn new(
        mut decoder: Box<dyn Decoder>,
        output_format: StreamFormat,
        start_frame: u64,
        speed: f32,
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

        let wsola = if speed.to_bits() == 1.0f32.to_bits() {
            None
        } else {
            Some(
                WsolaStage::new(speed, source_format.channels()).map_err(|err| match err {
                    WsolaError::InvalidSpeed { speed } => AudioError::Speed { speed },
                    WsolaError::InvalidChannels => AudioError::Config(
                        "time-stretch stage rejected the channel count".to_owned(),
                    ),
                })?,
            )
        };

        if start_frame > 0 {
            decoder.seek(start_frame, SeekMode::Accurate)?;
        }

        Ok(Self {
            decoder,
            source_format,
            output_format,
            mix,
            resampler,
            speed,
            wsola,
            stretched: Staging::new(source_capacity),
            wsola_flushed: false,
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

    /// Delay introduced by the time-stretch stage and the resampler, in
    /// output frames. The WSOLA delay is measured in stretched frames, so
    /// it is scaled by the resampler ratio before being added.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn delay_frames(&self) -> u64 {
        let resampler_delay = self
            .resampler
            .as_ref()
            .map_or(0, |resampler| resampler.delay_frames() as u64);
        let wsola_delay = self.wsola.as_ref().map_or(0, |wsola| {
            let ratio = f64::from(self.output_format.sample_rate())
                / f64::from(self.source_format.sample_rate());
            (wsola.delay_frames() as f64 * ratio) as u64
        });
        resampler_delay + wsola_delay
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
        self.stretched.clear();
        self.stage.clear();
        if let Some(resampler) = self.resampler.as_mut() {
            resampler.reset();
        }
        if let Some(wsola) = self.wsola.as_mut() {
            wsola.reset();
        }
        self.wsola_flushed = false;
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
        let resampler_needed = self
            .resampler
            .as_ref()
            .map_or(SOURCE_CHUNK_FRAMES, ResamplerStage::input_frames);

        // Pump decoder -> source staging -> time-stretch -> stretched
        // staging until the downstream stage has enough frames or the
        // stream ends.
        loop {
            self.fill_source(self.source_needed(resampler_needed))?;
            if self.wsola.is_some() {
                self.pump_wsola();
                if self.eof && self.source.frames(channels) == 0 {
                    self.flush_wsola();
                }
            }
            if self.downstream_ready(channels, resampler_needed) || self.eof {
                break;
            }
        }

        let wsola_active = self.wsola.is_some();
        let wsola_flushed = self.wsola_flushed;
        let Self {
            resampler,
            source,
            stretched,
            stage,
            eof,
            flushed,
            ..
        } = self;
        let input: &mut Staging = if wsola_active { stretched } else { source };

        if resampler.is_none() {
            let available = input.frames(channels);
            if available == 0 {
                *flushed = true;
                return Ok(());
            }

            let capacity_frames = stage.buf.len() / channels;
            let take = available.min(capacity_frames);
            let samples = take * channels;
            stage.buf[..samples].copy_from_slice(&input.buf[input.pos..input.pos + samples]);
            input.pos += samples;
            if input.pos == input.len {
                input.clear();
            }
            stage.pos = 0;
            stage.len = samples;

            if *eof && input.frames(channels) == 0 && (!wsola_active || wsola_flushed) {
                *flushed = true;
            }
            return Ok(());
        }

        let valid = input.frames(channels).min(resampler_needed);
        if valid == 0 {
            *flushed = true;
            return Ok(());
        }

        input.compact();
        let chunk_samples = resampler_needed * channels;
        for sample in &mut input.buf[valid * channels..chunk_samples] {
            *sample = 0.0;
        }

        let produced = resampler
            .as_mut()
            .expect("resampler checked above")
            .process(&input.buf[..chunk_samples], valid, &mut stage.buf)?;

        input.pos = chunk_samples.min(input.len);
        if input.pos == input.len {
            input.clear();
        }
        stage.pos = 0;
        stage.len = produced * channels;

        if *eof && input.frames(channels) == 0 && (!wsola_active || wsola_flushed) {
            *flushed = true;
        }

        Ok(())
    }

    /// Source frames needed to produce `resampler_needed` stretched frames.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn source_needed(&self, resampler_needed: usize) -> usize {
        if self.wsola.is_some() {
            (resampler_needed as f32 * self.speed).ceil() as usize
        } else {
            resampler_needed
        }
    }

    /// `true` when the staging feeding the downstream stage holds enough frames.
    fn downstream_ready(&self, channels: usize, resampler_needed: usize) -> bool {
        if self.wsola.is_some() {
            self.stretched.frames(channels) >= resampler_needed
        } else {
            self.source.frames(channels) >= resampler_needed
        }
    }

    /// Moves staged source frames through the time-stretch stage into the
    /// stretched staging.
    fn pump_wsola(&mut self) {
        let channels = usize::from(self.source_format.channels());
        let Some(wsola) = self.wsola.as_mut() else {
            return;
        };
        if self.source.frames(channels) == 0 {
            return;
        }
        self.stretched.compact();
        let written = wsola.process(
            &self.source.buf[self.source.pos..self.source.len],
            &mut self.stretched.buf[self.stretched.len..],
        );
        self.source.clear();
        self.stretched.len += written * channels;
    }

    /// Drains the time-stretch stage's tail into the stretched staging.
    fn flush_wsola(&mut self) {
        let channels = usize::from(self.source_format.channels());
        let Some(wsola) = self.wsola.as_mut() else {
            return;
        };
        loop {
            self.stretched.compact();
            let written = wsola.flush(&mut self.stretched.buf[self.stretched.len..]);
            self.stretched.len += written * channels;
            if written == 0 {
                // Nothing more written: either fully drained, or `stretched`
                // was full. Only the former marks the stage flushed.
                if self.stretched.len < self.stretched.buf.len() {
                    self.wsola_flushed = true;
                }
                break;
            }
            if self.stretched.frames(channels) >= self.stretched.buf.len() / channels {
                // No room for more; the downstream stage must consume
                // before the tail can drain.
                break;
            }
        }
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
