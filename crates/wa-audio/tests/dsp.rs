//! Engine integration for the processor hook and the visualisation tap.
//!
//! Every test drives a manually paced null sink, so playback is deterministic and needs no
//! audio device.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use wa_audio::{Engine, EngineConfig, EngineEvent, NullPump, NullSink};
use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::{AudioProcessor, StreamFormat};

const TIMEOUT: Duration = Duration::from_secs(10);

/// Decoder that produces a constant sample value, so processing is easy to verify.
struct ConstantDecoder {
    format: StreamFormat,
    position: u64,
    total: u64,
    info: DecoderInfo,
}

impl ConstantDecoder {
    fn new(sample_rate: u32, channels: u16, total: u64) -> Self {
        Self {
            format: StreamFormat::new(sample_rate, channels)
                .expect("valid format")
                .with_frames(Some(total)),
            position: 0,
            total,
            info: DecoderInfo {
                container: "test",
                codec: "pcm",
            },
        }
    }
}

impl Decoder for ConstantDecoder {
    fn format(&self) -> StreamFormat {
        self.format
    }

    fn info(&self) -> &DecoderInfo {
        &self.info
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize, CodecError> {
        let channels = usize::from(self.format.channels());
        let max_frames = out.len() / channels;
        let remaining = self.total.saturating_sub(self.position);
        let frames = max_frames.min(remaining as usize);
        out[..frames * channels].fill(0.25);
        self.position += frames as u64;
        Ok(frames)
    }

    fn seek(&mut self, frame: u64, _mode: SeekMode) -> Result<u64, CodecError> {
        self.position = frame.min(self.total);
        Ok(self.position)
    }
}

/// Processor that counts frames and adds a constant offset.
struct CountingProcessor {
    frames: Arc<AtomicU64>,
    shift: f32,
}

impl AudioProcessor for CountingProcessor {
    fn process(&mut self, samples: &mut [f32], format: StreamFormat) {
        let channels = usize::from(format.channels());
        self.frames
            .fetch_add((samples.len() / channels) as u64, Ordering::Relaxed);
        for sample in samples.iter_mut() {
            *sample += self.shift;
        }
    }

    fn reset(&mut self) {}
}

fn engine(sample_rate: u32, channels: u16) -> (Engine, NullPump) {
    let (sink, pump) = NullSink::manual();
    let engine = Engine::start(
        Box::new(sink),
        EngineConfig::new(StreamFormat::new(sample_rate, channels).expect("valid format")),
    )
    .expect("start");
    (engine, pump)
}

fn pump_until_audio(pump: &NullPump, frames: usize, channels: usize) -> (Vec<f32>, usize) {
    let mut buffer = vec![0.0_f32; frames * channels];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let produced = pump.pump_into(&mut buffer);
        if produced > 0 {
            return (buffer, produced);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the engine produced no audio");
}

#[test]
fn a_processor_sees_every_frame() {
    let (engine, pump) = engine(48_000, 2);
    let frames = Arc::new(AtomicU64::new(0));
    engine
        .set_processor(Some(Box::new(CountingProcessor {
            frames: Arc::clone(&frames),
            shift: 0.0,
        })))
        .expect("install processor");

    engine
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0)
        .expect("open");

    let mut buffer = vec![0.0_f32; 256 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        pump.pump_into(&mut buffer);
        if let Ok(EngineEvent::SourceEnded) = engine.events().try_recv() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    assert_eq!(
        frames.load(Ordering::Relaxed),
        20_000,
        "the processor must see exactly the decoded frames"
    );
    engine.shutdown().expect("shutdown");
}

#[test]
fn processor_output_reaches_the_sink() {
    let (plain, plain_pump) = engine(48_000, 2);
    plain
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0)
        .expect("open");
    let (reference, _) = pump_until_audio(&plain_pump, 256, 2);

    let (processed, processed_pump) = engine(48_000, 2);
    processed
        .set_processor(Some(Box::new(CountingProcessor {
            frames: Arc::new(AtomicU64::new(0)),
            shift: 0.25,
        })))
        .expect("install processor");
    processed
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0)
        .expect("open");
    let (actual, _) = pump_until_audio(&processed_pump, 256, 2);

    for (index, (left, right)) in actual.iter().zip(&reference).enumerate() {
        assert!(
            (left - (right + 0.25)).abs() < 1e-5,
            "sample {index}: {left} is not {right} + 0.25"
        );
    }

    plain.shutdown().expect("shutdown");
    processed.shutdown().expect("shutdown");
}

#[test]
fn changing_the_processor_does_not_interrupt_playback() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(ConstantDecoder::new(48_000, 2, 200_000)), 0)
        .expect("open");

    let mut buffer = vec![0.0_f32; 256 * 2];
    pump_until_audio(&pump, 256, 2);

    let frames = Arc::new(AtomicU64::new(0));
    engine
        .set_processor(Some(Box::new(CountingProcessor {
            frames: Arc::clone(&frames),
            shift: 0.0,
        })))
        .expect("install processor");

    let mut pumped = 0_usize;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline && frames.load(Ordering::Relaxed) < 2_048 {
        pumped += pump.pump_into(&mut buffer);
        std::thread::sleep(Duration::from_millis(2));
    }

    assert!(
        frames.load(Ordering::Relaxed) >= 2_048,
        "the new processor never saw audio"
    );
    assert!(pumped > 0, "the sink stopped receiving audio");
    assert!(
        engine.events().try_iter().all(|event| !matches!(
            event,
            EngineEvent::SourceEnded | EngineEvent::Underrun { .. } | EngineEvent::Error { .. }
        )),
        "swapping the processor must not interrupt playback"
    );

    engine.shutdown().expect("shutdown");
}

#[test]
fn visualization_consumer_receives_interleaved_samples() {
    let (mut engine, pump) = engine(48_000, 2);
    let mut consumer = engine
        .visualization_consumer()
        .expect("a visualisation tap");

    engine
        .open(Box::new(ConstantDecoder::new(48_000, 2, 48_000)), 0)
        .expect("open");

    let mut buffer = vec![0.0_f32; 1_024 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        pump.pump_into(&mut buffer);
        if let Ok(EngineEvent::SourceEnded) = engine.events().try_recv() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    let mut drained = Vec::new();
    let mut scratch = [0.0_f32; 4_096];
    loop {
        let count = consumer.pop(&mut scratch);
        if count == 0 {
            break;
        }
        drained.extend_from_slice(&scratch[..count]);
    }

    assert!(!drained.is_empty(), "the tap produced no samples");
    assert!(
        drained.iter().all(|sample| sample.is_finite()),
        "the tap produced a non-finite sample"
    );
    assert!(
        drained.len() <= 48_000 * 2,
        "the tap produced more samples than the decoded frames allow: {}",
        drained.len()
    );
    assert!(
        drained.iter().all(|sample| (sample - 0.25).abs() < 1e-5),
        "the tap must carry the processed mono signal"
    );

    engine.shutdown().expect("shutdown");
}

#[test]
fn a_removed_processor_leaves_the_signal_untouched() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .set_processor(Some(Box::new(CountingProcessor {
            frames: Arc::new(AtomicU64::new(0)),
            shift: 0.25,
        })))
        .expect("install processor");
    engine.set_processor(None).expect("remove processor");

    engine
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0)
        .expect("open");

    let (buffer, produced) = pump_until_audio(&pump, 256, 2);

    assert_eq!(produced, 256);
    assert!(
        buffer.iter().all(|sample| (sample - 0.25).abs() < 1e-6),
        "the decoder signal must reach the sink unchanged"
    );

    engine.shutdown().expect("shutdown");
}

#[test]
fn the_visualization_tap_can_only_be_taken_once() {
    let (mut engine, _pump) = engine(48_000, 2);

    assert!(engine.visualization_consumer().is_some());
    assert!(
        engine.visualization_consumer().is_none(),
        "a second take must return nothing rather than a second consumer"
    );

    engine.shutdown().expect("shutdown");
}
