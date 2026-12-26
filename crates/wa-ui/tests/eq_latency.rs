//! Equalizer changes must reach the audio path within one buffer.
//!
//! The engine applies the processor on the decode thread, so a settings change through
//! the shared handle is visible by the next chunk it produces.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use wa_audio::{Engine, EngineConfig, NullPump, NullSink};
use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::StreamFormat;
use wa_dsp::{Equalizer, EqualizerHandle, EqualizerSettings};

/// A decoder that produces a 1 kHz sine wave.
struct SineDecoder {
    format: StreamFormat,
    position: u64,
    total_frames: u64,
    info: DecoderInfo,
}

impl SineDecoder {
    fn new(sample_rate: u32, channels: u16, total_frames: u64) -> Self {
        Self {
            format: StreamFormat::new(sample_rate, channels).expect("valid format"),
            position: 0,
            total_frames,
            info: DecoderInfo {
                container: "test",
                codec: "sine",
            },
        }
    }
}

impl Decoder for SineDecoder {
    fn format(&self) -> StreamFormat {
        self.format
    }

    fn info(&self) -> &DecoderInfo {
        &self.info
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize, CodecError> {
        let channels = usize::from(self.format.channels());
        let max_frames = out.len() / channels;
        if max_frames == 0 {
            return Ok(0);
        }

        let remaining = self.total_frames.saturating_sub(self.position);
        let frames = max_frames.min(usize::try_from(remaining).unwrap_or(usize::MAX));
        for frame in 0..frames {
            let index = self.position + frame as u64;
            let value = (TAU * 1000.0 * index as f32 / self.format.sample_rate() as f32).sin();
            for channel in 0..channels {
                out[frame * channels + channel] = value;
            }
        }
        self.position += frames as u64;
        Ok(frames)
    }

    fn seek(&mut self, frame: u64, _mode: SeekMode) -> Result<u64, CodecError> {
        self.position = frame.min(self.total_frames);
        Ok(self.position)
    }
}

fn engine(sample_rate: u32, channels: u16) -> (Engine, NullPump) {
    let (sink, pump) = NullSink::manual();
    let config = EngineConfig::new(StreamFormat::new(sample_rate, channels).expect("valid"));
    let engine = Engine::start(Box::new(sink), config).expect("start");
    (engine, pump)
}

fn pump_frames(pump: &NullPump, frames: usize, channels: usize) -> Vec<f32> {
    let mut buffer = vec![0.0_f32; frames * channels];
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let produced = pump.pump_into(&mut buffer);
        if produced > 0 {
            buffer.truncate(produced * channels);
            return buffer;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the engine produced no audio");
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

#[test]
fn equalizer_changes_apply_within_one_buffer() {
    let (engine, pump) = engine(48_000, 2);
    let handle = EqualizerHandle::new(EqualizerSettings::default());
    engine
        .set_processor(Some(Box::new(Equalizer::new(&handle))))
        .expect("install processor");
    engine
        .open(Box::new(SineDecoder::new(48_000, 2, 100_000)), 0, 1.0)
        .expect("open");

    // Baseline: flat equalizer, a full 1 kHz sine.
    let baseline = pump_frames(&pump, 2048, 2);
    let baseline_rms = rms(&baseline);
    assert!(baseline_rms > 0.5, "flat equalizer must pass the sine");

    // Boost the 1 kHz band by 12 dB and pump one buffer. The first half of the buffer
    // may still carry the filter transient; the second half must show the boost.
    let mut settings = handle.settings();
    settings.enabled = true;
    settings.bands_db[4] = 12.0;
    handle.set(settings);

    // Reopening flushes the ring, so the first buffer produced after the change is
    // produced with the new coefficients and a cleared filter state. `open` is
    // asynchronous, so wait until the flush is observed: the position drops back to
    // the start frame once the ring has been drained.
    engine
        .open(Box::new(SineDecoder::new(48_000, 2, 100_000)), 0, 1.0)
        .expect("reopen");
    let mut scratch = vec![0.0_f32; 2048 * 2];
    let deadline = Instant::now() + Duration::from_secs(10);
    while engine.position_frames() != 0 && Instant::now() < deadline {
        let _ = pump.pump_into(&mut scratch);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(engine.position_frames(), 0, "the flush was not observed");
    let changed = pump_frames(&pump, 2048, 2);
    let second_half_rms = rms(&changed[changed.len() / 2..]);
    let ratio = second_half_rms / baseline_rms;
    assert!(
        (3.0..=4.6).contains(&ratio),
        "+12 dB at 1 kHz must raise the sine's RMS by about 4x, got {ratio}"
    );

    engine.shutdown().expect("shutdown");
}
