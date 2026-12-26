//! Symphonia-backed decoder implementation.

use crate::decoder::{Decoder, DecoderInfo, SeekMode};
use crate::error::CodecError;
use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use symphonia::core::audio::Channels;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::{Error as SymphoniaError, SeekErrorKind};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{
    FormatOptions, FormatReader, SeekMode as SymphoniaSeekMode, SeekTo, TrackType,
};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};
use symphonia::default::{get_codecs, get_probe};
use wa_core::StreamFormat;
use wa_net::HttpSource;

/// The path reported in errors that concern bytes rather than a file.
const BYTES_PATH: &str = "<bytes>";

/// Frames decoded per iteration while discarding audio after a seek.
const DISCARD_CHUNK_FRAMES: usize = 4096;

/// How far before the target a seek is attempted.
///
/// Lossy decoders need the tail of the preceding packet to reconstruct the first frames
/// after a seek, and some containers refuse seeks close to the end of the stream. Seeking
/// early and decoding forward to the exact frame solves both.
const SEEK_PREROLL_FRAMES: u64 = 4_096;

/// A decoder backed by symphonia's format readers and audio decoders.
///
/// Gapless trimming is enabled, so encoder delay and padding frames never reach the
/// engine and [`StreamFormat::frames`] matches the number of frames that will be decoded.
pub struct SymphoniaDecoder {
    path: PathBuf,
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    format: StreamFormat,
    info: DecoderInfo,
    /// Decoded samples that have not been handed to the caller yet.
    pending: Vec<f32>,
    /// Read position within `pending`, in samples.
    pending_pos: usize,
    frames_read: u64,
    eof: bool,
}

impl std::fmt::Debug for SymphoniaDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SymphoniaDecoder")
            .field("path", &self.path)
            .field("format", &self.format)
            .field("info", &self.info)
            .field("frames_read", &self.frames_read)
            .field("eof", &self.eof)
            .finish_non_exhaustive()
    }
}

impl SymphoniaDecoder {
    /// Opens `path` and prepares its first audio track for decoding.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be opened, holds no decodable audio track,
    /// uses an unsupported format, or is malformed.
    pub fn open(path: &Path) -> Result<Self, CodecError> {
        let file = File::open(path).map_err(|source| CodecError::Open {
            path: path.to_path_buf(),
            source,
        })?;

        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
            hint.with_extension(extension);
        }

        Self::from_media_source(Box::new(file), path.to_path_buf(), &hint)
    }

    /// Opens an HTTP stream with the decoder that matches its content.
    ///
    /// The URL's file extension is used only as a hint; the container is detected from the
    /// content.
    ///
    /// # Errors
    ///
    /// Returns an error when the URL cannot be reached, holds no decodable audio track,
    /// uses an unsupported format, or is malformed.
    pub fn open_url(url: &str) -> Result<Self, CodecError> {
        let source = HttpSource::open(url).map_err(|err| CodecError::Open {
            path: PathBuf::from(url),
            source: std::io::Error::other(err.to_string()),
        })?;

        let mut hint = Hint::new();
        if let Some(extension) = url_extension(url) {
            hint.with_extension(extension);
        }

        Self::from_media_source(Box::new(source), PathBuf::from(url), &hint)
    }

    /// Opens an in-memory buffer with the decoder that matches its content.
    ///
    /// The container is detected from the content; the buffer needs no file name.
    ///
    /// # Errors
    ///
    /// Returns an error when the buffer holds no decodable audio track, uses an unsupported
    /// format, or is malformed.
    pub fn open_bytes(bytes: &[u8]) -> Result<Self, CodecError> {
        // The decoder owns the stream for its whole lifetime, so the bytes are copied into
        // an owned buffer the source can hand out.
        let source = Cursor::new(bytes.to_vec());

        Self::from_media_source(Box::new(source), PathBuf::from(BYTES_PATH), &Hint::new())
    }

    /// Prepares a decoder for a media source.
    fn from_media_source(
        source: Box<dyn MediaSource>,
        path: PathBuf,
        hint: &Hint,
    ) -> Result<Self, CodecError> {
        let stream = MediaSourceStream::new(source, MediaSourceStreamOptions::default());

        let reader = get_probe()
            .probe(
                hint,
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|err| map_open_error(&path, err))?;

        let track = reader
            .default_track(TrackType::Audio)
            .or_else(|| {
                reader
                    .tracks()
                    .iter()
                    .find(|track| matches!(track.codec_params, Some(CodecParameters::Audio(_))))
            })
            .cloned()
            .ok_or_else(|| CodecError::NoAudioTrack { path: path.clone() })?;

        let params = track
            .codec_params
            .as_ref()
            .and_then(CodecParameters::audio)
            .cloned()
            .ok_or_else(|| CodecError::NoAudioTrack { path: path.clone() })?;

        let sample_rate = params.sample_rate.ok_or_else(|| CodecError::Unsupported {
            path: path.clone(),
            reason: "the audio track does not declare a sample rate".to_owned(),
        })?;
        let channel_count = params
            .channels
            .as_ref()
            .map(Channels::count)
            .ok_or_else(|| CodecError::Unsupported {
                path: path.clone(),
                reason: "the audio track does not declare a channel layout".to_owned(),
            })?;
        let channels = u16::try_from(channel_count).map_err(|_| CodecError::Unsupported {
            path: path.clone(),
            reason: format!("{channel_count} channels are not supported"),
        })?;

        let format =
            StreamFormat::new(sample_rate, channels).map_err(|err| CodecError::Unsupported {
                path: path.clone(),
                reason: err.to_string(),
            })?;

        let decoder = get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|err| CodecError::Unsupported {
                path: path.clone(),
                reason: err.to_string(),
            })?;

        let info = DecoderInfo {
            container: reader.format_info().short_name,
            codec: decoder.codec_info().short_name,
        };

        Ok(Self {
            path,
            reader,
            decoder,
            track_id: track.id,
            time_base: track.time_base,
            format: format.with_frames(track.num_frames),
            info,
            pending: Vec::new(),
            pending_pos: 0,
            frames_read: 0,
            eof: false,
        })
    }

    /// Decodes the next packet of the selected track into `pending`.
    ///
    /// Returns the packet timestamp and the number of frames it produced, or `None` at end
    /// of stream. A packet may legitimately produce zero frames: containers such as Ogg
    /// emit pre-roll packets that only prime the decoder.
    fn decode_next(&mut self) -> Result<Option<(Timestamp, usize)>, CodecError> {
        loop {
            let packet = match self.reader.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.eof = true;
                    return Ok(None);
                }
                Err(err) => return Err(map_read_error(&self.path, err)),
            };

            if packet.track_id != self.track_id {
                continue;
            }

            match self.decoder.decode(&packet) {
                Ok(buffer) => {
                    let spec = buffer.spec();
                    let planes = spec.channels().count();
                    if planes != usize::from(self.format.channels())
                        || spec.rate() != self.format.sample_rate()
                    {
                        return Err(CodecError::Malformed {
                            path: self.path.clone(),
                            reason: format!(
                                "stream changed from {} Hz / {} channels to {} Hz / {planes} channels",
                                self.format.sample_rate(),
                                self.format.channels(),
                                spec.rate()
                            ),
                        });
                    }

                    let frames = buffer.frames();
                    let samples = frames * planes;
                    self.pending.clear();
                    self.pending.resize(samples, 0.0);
                    buffer.copy_to_slice_interleaved::<f32, _>(self.pending.as_mut_slice());
                    self.pending_pos = 0;
                    return Ok(Some((packet.pts, frames)));
                }
                // A single undecodable packet is skipped; decoding continues with the next one.
                Err(SymphoniaError::DecodeError(_)) => {}
                Err(SymphoniaError::ResetRequired) => self.decoder.reset(),
                Err(err) => return Err(map_read_error(&self.path, err)),
            }
        }
    }

    /// Converts a track timestamp into a playable frame index.
    ///
    /// The conversion is exact integer arithmetic — `ticks * numer / denom` seconds times
    /// the sample rate — because going through floating-point seconds loses up to a frame
    /// at rates such as 44.1 kHz, which would make every accurate seek land one frame off.
    ///
    /// Encoder delay is *not* subtracted: containers that carry delay either express it as
    /// a pre-roll packet with a negative timestamp (Ogg) or let the decoder trim it, and in
    /// both cases the timestamps of decoded frames already address playable frames.
    fn frames_from_timestamp(&self, timestamp: Timestamp) -> u64 {
        let Some(time_base) = self.time_base else {
            return 0;
        };

        let ticks = i128::from(timestamp.get());
        let numer = i128::from(time_base.numer.get());
        let denom = i128::from(time_base.denom.get());
        let rate = i128::from(self.format.sample_rate());

        let frames = (ticks * numer * rate).div_euclid(denom);

        if frames <= 0 {
            0
        } else {
            u64::try_from(frames).unwrap_or(u64::MAX)
        }
    }

    /// Positions the reader at `target` and returns the playable frame index it reached.
    fn seek_to(&mut self, target: u64, mode: SeekMode) -> Result<u64, CodecError> {
        let seconds = target as f64 / f64::from(self.format.sample_rate());
        let time = Time::try_from_secs_f64(seconds).ok_or_else(|| CodecError::Seek {
            path: self.path.clone(),
            reason: format!("position {target} is out of range"),
        })?;

        let symphonia_mode = match mode {
            SeekMode::Accurate => SymphoniaSeekMode::Accurate,
            SeekMode::Coarse => SymphoniaSeekMode::Coarse,
        };

        self.reader
            .seek(
                symphonia_mode,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|err| map_seek_error(&self.path, err))?;

        self.decoder.reset();
        self.pending.clear();
        self.pending_pos = 0;
        self.eof = false;

        // The reader may land on a pre-roll packet that decodes to no audio at all, so the
        // anchor is taken from the first packet that actually produces frames.
        let anchor = loop {
            match self.decode_next()? {
                Some((timestamp, frames)) if frames > 0 => {
                    break self.frames_from_timestamp(timestamp);
                }
                Some(_) => {}
                None => break self.format.frames().unwrap_or(target),
            }
        };

        self.frames_read = anchor;
        Ok(anchor)
    }
}

impl Decoder for SymphoniaDecoder {
    fn format(&self) -> StreamFormat {
        self.format
    }

    fn info(&self) -> &DecoderInfo {
        &self.info
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize, CodecError> {
        let channels = usize::from(self.format.channels());
        let capacity_frames = out.len() / channels;
        if capacity_frames == 0 {
            return Ok(0);
        }

        let mut written = 0;
        while written < capacity_frames {
            if self.pending_pos < self.pending.len() {
                let available = (self.pending.len() - self.pending_pos) / channels;
                let take = available.min(capacity_frames - written);
                let samples = take * channels;
                let start = self.pending_pos;
                out[written * channels..written * channels + samples]
                    .copy_from_slice(&self.pending[start..start + samples]);
                self.pending_pos = start + samples;
                written += take;
                continue;
            }

            if self.eof || self.decode_next()?.is_none() {
                break;
            }
        }

        self.frames_read += written as u64;
        Ok(written)
    }

    fn seek(&mut self, frame: u64, mode: SeekMode) -> Result<u64, CodecError> {
        let mut backoff = SEEK_PREROLL_FRAMES.min(frame);

        // Retry with a larger backoff when the container refuses the seek or lands past the
        // target; one attempt always remains at the requested position itself.
        loop {
            let target = frame - backoff;
            match self.seek_to(target, mode) {
                Ok(anchor) if anchor <= frame => break,
                Ok(_) | Err(_) if backoff < frame => {
                    backoff = backoff.saturating_mul(2).min(frame);
                }
                Ok(_) => break,
                Err(err) => return Err(err),
            }
        }

        // Decode forward to the exact frame; the discarded audio also primes lossy decoders.
        let channels = usize::from(self.format.channels());
        let mut scratch = vec![0.0_f32; channels * DISCARD_CHUNK_FRAMES];
        while self.frames_read < frame {
            let wanted = usize::try_from(frame - self.frames_read)
                .unwrap_or(DISCARD_CHUNK_FRAMES)
                .min(DISCARD_CHUNK_FRAMES);
            if self.read(&mut scratch[..wanted * channels])? == 0 {
                break;
            }
        }

        Ok(self.frames_read)
    }
}

/// The file extension of a URL, if it has one.
fn url_extension(url: &str) -> Option<&str> {
    let path = url.split(['?', '#']).next()?;
    let extension = path.rsplit_once('.')?.1;
    if extension.is_empty() || extension.contains('/') {
        return None;
    }
    Some(extension)
}

/// Maps a failure while probing a stream.
fn map_open_error(path: &Path, err: SymphoniaError) -> CodecError {
    match err {
        SymphoniaError::Unsupported(reason) => CodecError::Unsupported {
            path: path.to_path_buf(),
            reason: reason.to_owned(),
        },
        SymphoniaError::IoError(source) => CodecError::Io {
            path: path.to_path_buf(),
            source,
        },
        other => CodecError::Malformed {
            path: path.to_path_buf(),
            reason: other.to_string(),
        },
    }
}

/// Maps a failure while demuxing or decoding.
fn map_read_error(path: &Path, err: SymphoniaError) -> CodecError {
    match err {
        SymphoniaError::IoError(source) => CodecError::Io {
            path: path.to_path_buf(),
            source,
        },
        SymphoniaError::Unsupported(reason) => CodecError::Unsupported {
            path: path.to_path_buf(),
            reason: reason.to_owned(),
        },
        other => CodecError::Malformed {
            path: path.to_path_buf(),
            reason: other.to_string(),
        },
    }
}

/// Describes why a seek failed.
///
/// Symphonia keeps its own description private, so the kinds are named here; this also
/// keeps our diagnostics independent of upstream wording changes.
fn seek_reason(kind: &SeekErrorKind) -> &'static str {
    match kind {
        SeekErrorKind::Unseekable => "the stream is not seekable",
        SeekErrorKind::ForwardOnly => "the stream can only be seeked forward",
        SeekErrorKind::OutOfRange => "the requested position is out of range",
        SeekErrorKind::InvalidTrack => "the stream has no such track",
        _ => "the stream could not be seeked",
    }
}

/// Maps a failure while seeking.
fn map_seek_error(path: &Path, err: SymphoniaError) -> CodecError {
    match err {
        SymphoniaError::IoError(source) => CodecError::Io {
            path: path.to_path_buf(),
            source,
        },
        SymphoniaError::SeekError(kind) => CodecError::Seek {
            path: path.to_path_buf(),
            reason: seek_reason(&kind).to_owned(),
        },
        SymphoniaError::Unsupported(reason) => CodecError::Unsupported {
            path: path.to_path_buf(),
            reason: reason.to_owned(),
        },
        other => CodecError::Seek {
            path: path.to_path_buf(),
            reason: other.to_string(),
        },
    }
}
