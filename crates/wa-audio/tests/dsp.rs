//! Engine integration for the processor hook and the visualisation tap.
//!
//! Every test drives a manually paced null sink, so playback is deterministic and needs no
//! audio device.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use wa_audio::{ChannelLayout, ChannelMix, Engine, EngineConfig, EngineEvent, NullPump, NullSink};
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
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0, 1.0)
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
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0, 1.0)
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
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0, 1.0)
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
        .open(Box::new(ConstantDecoder::new(48_000, 2, 200_000)), 0, 1.0)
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
        .open(Box::new(ConstantDecoder::new(48_000, 2, 48_000)), 0, 1.0)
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
        .open(Box::new(ConstantDecoder::new(48_000, 2, 20_000)), 0, 1.0)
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

#[test]
fn channel_layout_from_channel_count_maps_named_layouts() {
    assert_eq!(
        ChannelLayout::from_channel_count(1),
        Some(ChannelLayout::Mono)
    );
    assert_eq!(
        ChannelLayout::from_channel_count(2),
        Some(ChannelLayout::Stereo)
    );
    assert_eq!(
        ChannelLayout::from_channel_count(4),
        Some(ChannelLayout::Quad)
    );
    assert_eq!(
        ChannelLayout::from_channel_count(6),
        Some(ChannelLayout::Surround51)
    );
    assert_eq!(
        ChannelLayout::from_channel_count(8),
        Some(ChannelLayout::Surround71)
    );
    assert_eq!(ChannelLayout::Mono.channel_count(), 1);
    assert_eq!(ChannelLayout::Stereo.channel_count(), 2);
    assert_eq!(ChannelLayout::Quad.channel_count(), 4);
    assert_eq!(ChannelLayout::Surround51.channel_count(), 6);
    assert_eq!(ChannelLayout::Surround71.channel_count(), 8);
}

#[test]
fn channel_layout_from_channel_count_rejects_unnamed_counts() {
    for count in [0, 3, 5, 7, 9] {
        assert_eq!(
            ChannelLayout::from_channel_count(count),
            None,
            "count {count} has no named layout"
        );
    }
}

#[test]
fn channel_mix_accepts_any_pair_in_1_to_8_and_rejects_outside() {
    for source in 1..=8 {
        for output in 1..=8 {
            assert!(
                ChannelMix::new(source, output).is_ok(),
                "{source}->{output} must be accepted"
            );
        }
    }
    assert!(ChannelMix::new(0, 2).is_err());
    assert!(ChannelMix::new(2, 0).is_err());
    assert!(ChannelMix::new(9, 2).is_err());
    assert!(ChannelMix::new(2, 9).is_err());
}

#[test]
fn surround51_to_stereo_uses_downmix_coefficients() {
    let mix = ChannelMix::new(6, 2).expect("supported");
    // Frame 1: L=1, R=0, C=1, LFE=0, Ls=1, Rs=0.
    // Frame 2: only LFE=10, which must be dropped.
    let source = [
        1.0_f32, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0,
    ];
    let mut output = [0.0_f32; 4];
    assert_eq!(mix.apply(&source, &mut output), 2);
    assert!((output[0] - 2.414).abs() < 1e-5, "L_out was {}", output[0]);
    assert!((output[1] - 0.707).abs() < 1e-5, "R_out was {}", output[1]);
    assert_eq!(output[2], 0.0);
    assert_eq!(output[3], 0.0);
}

#[test]
fn stereo_to_surround51_upmix_duplicates_front_to_surrounds() {
    let mix = ChannelMix::new(2, 6).expect("supported");
    let mut output = [0.0_f32; 6];
    assert_eq!(mix.apply(&[1.0, 0.5], &mut output), 1);
    // L, R, C, LFE, Ls, Rs: surrounds duplicate the front, C and LFE get 0.
    assert_eq!(output, [1.0, 0.5, 0.0, 0.0, 1.0, 0.5]);
}

#[test]
fn surround51_to_mono_is_mean_of_non_lfe_channels() {
    let mix = ChannelMix::new(6, 1).expect("supported");
    // L=1, R=2, C=3, LFE=100 (dropped), Ls=4, Rs=5: mean of 1, 2, 3, 4, 5.
    let mut output = [0.0_f32; 1];
    assert_eq!(mix.apply(&[1.0, 2.0, 3.0, 100.0, 4.0, 5.0], &mut output), 1);
    assert_eq!(output, [3.0]);
}

#[test]
fn mono_and_stereo_conversions_are_unchanged() {
    let mix = ChannelMix::new(1, 2).expect("supported");
    let mut output = [0.0_f32; 4];
    assert_eq!(mix.apply(&[0.5, -0.5], &mut output), 2);
    assert_eq!(output, [0.5, 0.5, -0.5, -0.5]);

    let mix = ChannelMix::new(2, 1).expect("supported");
    let mut output = [0.0_f32; 2];
    assert_eq!(mix.apply(&[1.0, 0.0, -1.0, 1.0], &mut output), 2);
    assert_eq!(output, [0.5, 0.0]);
}

#[test]
fn quad_to_stereo_folds_surrounds_at_downmix_gain() {
    let mix = ChannelMix::new(4, 2).expect("supported");
    // L=1, R=1, Ls=1, Rs=1.
    let mut output = [0.0_f32; 2];
    assert_eq!(mix.apply(&[1.0, 1.0, 1.0, 1.0], &mut output), 1);
    assert!((output[0] - 1.707).abs() < 1e-5, "L_out was {}", output[0]);
    assert!((output[1] - 1.707).abs() < 1e-5, "R_out was {}", output[1]);
}

#[test]
fn surround51_to_quad_drops_centre_and_lfe() {
    let mix = ChannelMix::new(6, 4).expect("supported");
    // L=1, R=2, C=10, LFE=10, Ls=3, Rs=4.
    let mut output = [0.0_f32; 4];
    assert_eq!(mix.apply(&[1.0, 2.0, 10.0, 10.0, 3.0, 4.0], &mut output), 1);
    assert_eq!(output, [1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn stereo_to_quad_upmix_duplicates_front_to_surrounds() {
    let mix = ChannelMix::new(2, 4).expect("supported");
    let mut output = [0.0_f32; 4];
    assert_eq!(mix.apply(&[1.0, 0.5], &mut output), 1);
    // L, R, Ls, Rs.
    assert_eq!(output, [1.0, 0.5, 1.0, 0.5]);
}

#[test]
fn same_layout_mixes_copy_samples() {
    for count in [4, 6, 8] {
        let mix = ChannelMix::new(count, count).expect("supported");
        assert!(mix.is_identity());
        let source = vec![0.25_f32; usize::from(count)];
        let mut output = vec![0.0_f32; usize::from(count)];
        assert_eq!(mix.apply(&source, &mut output), 1);
        assert_eq!(output, source);
    }
}
