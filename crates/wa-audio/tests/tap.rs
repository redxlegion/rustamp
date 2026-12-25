//! Engine integration for the visualisation tap: interleaved samples and the
//! channel count the UI uses to interpret them.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::time::{Duration, Instant};
use wa_audio::{Engine, EngineConfig, EngineEvent, NullPump, NullSink};
use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::StreamFormat;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Decoder that produces a distinct constant value per channel, so interleaving
/// can be verified sample by sample.
struct ChannelDecoder {
    format: StreamFormat,
    position: u64,
    total: u64,
    left: f32,
    right: f32,
    info: DecoderInfo,
}

impl ChannelDecoder {
    fn new(sample_rate: u32, channels: u16, total: u64, left: f32, right: f32) -> Self {
        Self {
            format: StreamFormat::new(sample_rate, channels)
                .expect("valid format")
                .with_frames(Some(total)),
            position: 0,
            total,
            left,
            right,
            info: DecoderInfo {
                container: "test",
                codec: "pcm",
            },
        }
    }
}

impl Decoder for ChannelDecoder {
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
        for frame in out[..frames * channels].chunks_exact_mut(channels) {
            frame[0] = self.left;
            if channels > 1 {
                frame[1] = self.right;
            }
        }
        self.position += frames as u64;
        Ok(frames)
    }

    fn seek(&mut self, frame: u64, _mode: SeekMode) -> Result<u64, CodecError> {
        self.position = frame.min(self.total);
        Ok(self.position)
    }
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

fn drain_until_ended(engine: &Engine, pump: &NullPump) {
    let mut buffer = vec![0.0_f32; 1_024 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        pump.pump_into(&mut buffer);
        if let Ok(EngineEvent::SourceEnded) = engine.events().try_recv() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the engine never reported the source ended");
}

#[test]
fn tap_reports_two_channels_by_default() {
    let (mut engine, _pump) = engine(48_000, 1);
    let tap = engine
        .visualization_consumer()
        .expect("a visualisation tap");
    assert_eq!(tap.channels(), 2, "the tap defaults to two channels");

    engine.shutdown().expect("shutdown");
}

#[test]
fn opening_a_mono_stream_sets_the_tap_to_one_channel() {
    let (mut engine, _pump) = engine(48_000, 1);
    let tap = engine
        .visualization_consumer()
        .expect("a visualisation tap");

    engine
        .open(
            Box::new(ChannelDecoder::new(48_000, 1, 1_024, 0.25, -0.25)),
            0,
            1.0,
        )
        .expect("open");
    assert_eq!(tap.channels(), 1, "a mono open stream means one channel");

    engine.shutdown().expect("shutdown");
}

#[test]
fn tap_publishes_interleaved_samples() {
    let (mut engine, pump) = engine(48_000, 2);
    let mut tap = engine
        .visualization_consumer()
        .expect("a visualisation tap");

    engine
        .open(
            Box::new(ChannelDecoder::new(48_000, 2, 4_096, 0.25, -0.25)),
            0,
            1.0,
        )
        .expect("open");
    drain_until_ended(&engine, &pump);

    let mut drained = Vec::new();
    let mut scratch = [0.0_f32; 4_096];
    loop {
        let count = tap.pop(&mut scratch);
        if count == 0 {
            break;
        }
        drained.extend_from_slice(&scratch[..count]);
    }

    assert!(!drained.is_empty(), "the tap produced no samples");
    assert!(
        drained.len() <= 4_096 * 2,
        "the tap produced more samples than the decoded frames allow: {}",
        drained.len()
    );
    assert!(
        drained.len().is_multiple_of(2),
        "interleaved samples must arrive in whole frames: {}",
        drained.len()
    );
    for (index, sample) in drained.iter().enumerate() {
        let expected = if index % 2 == 0 { 0.25 } else { -0.25 };
        assert!(
            (*sample - expected).abs() < 1e-6,
            "sample {index}: {sample} is not {expected}; left and right channels are not interleaved"
        );
    }

    engine.shutdown().expect("shutdown");
}
