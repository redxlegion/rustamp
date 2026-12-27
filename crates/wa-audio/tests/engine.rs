//! End-to-end tests for the audio engine.
//!
//! Every test drives the engine through a manually paced null sink, so playback is
//! deterministic and needs no audio device.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wa_audio::{
    AudioSource, Engine, EngineConfig, EngineEvent, Gain, NullPump, NullSink, OutputError,
    OutputSink, Session, SinkConfig,
};
use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::{Pan, StreamFormat, Volume};

const TIMEOUT: Duration = Duration::from_secs(10);

/// Deterministic, effectively non-periodic sample for a frame index and channel.
///
/// The bit-mix after the multiply breaks the linear correlation between
/// sequences at different offsets, so two decoders with different offsets
/// produce approximately independent audio.
fn sample_at(index: u64, channel: usize) -> f32 {
    let mut hashed = index
        .wrapping_mul(2_654_435_761)
        .wrapping_add(channel as u64 * 97);
    hashed ^= hashed >> 16;
    hashed = hashed.wrapping_mul(2_654_435_761);
    hashed ^= hashed >> 13;
    // The high bits are well mixed; the low bits of a multiply hash are not.
    ((hashed >> 32) % 65_536) as f32 / 32_768.0 - 1.0
}

struct TestDecoder {
    format: StreamFormat,
    total_frames: u64,
    position: u64,
    info: DecoderInfo,
    fail_at: Option<u64>,
    /// Offset added to the sample hash input, so two decoders produce
    /// uncorrelated audio.
    offset: u64,
    fail_seek: bool,
    /// Records what the decoder produced and where it was seeked.
    log: Option<Arc<DecoderLog>>,
}

/// What a decoder produced and where it was seeked.
#[derive(Default)]
struct DecoderLog {
    seeks: Mutex<Vec<u64>>,
    produced: AtomicU64,
}

impl DecoderLog {
    /// The positions the decoder was asked to seek to.
    ///
    /// A seek that fails is recorded as well: the position is where the
    /// decoder was asked to go.
    fn seeks(&self) -> Vec<u64> {
        self.seeks.lock().expect("decoder log poisoned").clone()
    }

    /// The number of frames the decoder produced.
    fn produced(&self) -> u64 {
        self.produced.load(Ordering::SeqCst)
    }
}

impl TestDecoder {
    fn new(sample_rate: u32, channels: u16, total_frames: u64) -> Self {
        Self {
            format: StreamFormat::new(sample_rate, channels)
                .expect("valid format")
                .with_frames(Some(total_frames)),
            total_frames,
            position: 0,
            info: DecoderInfo {
                container: "test",
                codec: "pcm",
            },
            fail_at: None,
            offset: 0,
            fail_seek: false,
            log: None,
        }
    }

    fn with_offset(sample_rate: u32, channels: u16, total_frames: u64, offset: u64) -> Self {
        Self {
            offset,
            ..Self::new(sample_rate, channels, total_frames)
        }
    }

    fn failing_at(sample_rate: u32, channels: u16, total_frames: u64, fail_at: u64) -> Self {
        Self {
            fail_at: Some(fail_at),
            ..Self::new(sample_rate, channels, total_frames)
        }
    }

    /// Makes every seek fail.
    fn failing_seek(mut self) -> Self {
        self.fail_seek = true;
        self
    }

    /// Records what the decoder produced and where it was seeked.
    fn with_log(mut self, log: Arc<DecoderLog>) -> Self {
        self.log = Some(log);
        self
    }
}

impl Decoder for TestDecoder {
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

        if let Some(limit) = self.fail_at
            && self.position >= limit
        {
            return Err(CodecError::Malformed {
                path: PathBuf::from("test-decoder"),
                reason: "injected failure".to_owned(),
            });
        }

        let remaining = self.total_frames.saturating_sub(self.position);
        let frames = max_frames.min(remaining as usize);
        for frame in 0..frames {
            let index = self.position + frame as u64;
            for channel in 0..channels {
                out[frame * channels + channel] = sample_at(index + self.offset, channel);
            }
        }
        self.position += frames as u64;
        if let Some(log) = &self.log {
            log.produced.fetch_add(frames as u64, Ordering::SeqCst);
        }
        Ok(frames)
    }

    fn seek(&mut self, frame: u64, _mode: SeekMode) -> Result<u64, CodecError> {
        if let Some(log) = &self.log {
            log.seeks.lock().expect("decoder log poisoned").push(frame);
        }
        if self.fail_seek {
            return Err(CodecError::Malformed {
                path: PathBuf::from("test-decoder"),
                reason: "injected seek failure".to_owned(),
            });
        }
        self.position = frame.min(self.total_frames);
        Ok(self.position)
    }
}

fn config(sample_rate: u32, channels: u16) -> EngineConfig {
    EngineConfig::new(StreamFormat::new(sample_rate, channels).expect("valid format"))
}

/// Drains a session fully and returns the total number of output frames.
fn drain_session(session: &mut Session, channels: usize) -> usize {
    let mut buffer = vec![0.0_f32; 4_096 * channels];
    let mut total = 0;
    loop {
        let frames = session
            .produce(&mut buffer, Gain::new(1.0, 0.0))
            .expect("produce");
        total += frames;
        if frames == 0 || session.is_finished() {
            break;
        }
    }
    total
}

#[test]
fn speed_two_produces_half_the_frames_of_speed_one() {
    let output = StreamFormat::new(48_000, 2).expect("valid format");
    let mut slow = Session::new(
        Box::new(TestDecoder::new(44_100, 2, 220_500)),
        output,
        0,
        1.0,
    )
    .expect("session at speed 1.0");
    let mut fast = Session::new(
        Box::new(TestDecoder::new(44_100, 2, 220_500)),
        output,
        0,
        2.0,
    )
    .expect("session at speed 2.0");

    let slow_frames = drain_session(&mut slow, 2);
    let fast_frames = drain_session(&mut fast, 2);
    assert!(
        (fast_frames as f64 / slow_frames as f64 - 0.5).abs() < 0.01,
        "speed 2.0 produced {fast_frames} frames vs speed 1.0 {slow_frames}"
    );
}

#[test]
fn delay_frames_grows_with_speed() {
    let output = StreamFormat::new(48_000, 2).expect("valid format");
    let plain = Session::new(
        Box::new(TestDecoder::new(44_100, 2, 20_000)),
        output,
        0,
        1.0,
    )
    .expect("session at speed 1.0");
    let stretched = Session::new(
        Box::new(TestDecoder::new(44_100, 2, 20_000)),
        output,
        0,
        2.0,
    )
    .expect("session at speed 2.0");
    assert!(
        stretched.delay_frames() > plain.delay_frames(),
        "speed 2.0 delay {} not above speed 1.0 delay {}",
        stretched.delay_frames(),
        plain.delay_frames()
    );
}

fn engine(sample_rate: u32, channels: u16) -> (Engine, NullPump) {
    let (sink, pump) = NullSink::manual();
    let engine = Engine::start(Box::new(sink), config(sample_rate, channels)).expect("start");
    (engine, pump)
}

/// Pumps until real audio arrives and returns the buffer plus the frame count produced.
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

fn wait_for_event(engine: &Engine, predicate: impl Fn(&EngineEvent) -> bool) -> EngineEvent {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        while let Ok(event) = engine.events().try_recv() {
            if predicate(&event) {
                return event;
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for an engine event");
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn engine_plays_audio_that_matches_the_source() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");

    let (buffer, produced) = pump_until_audio(&pump, 256, 2);

    assert_eq!(produced, 256);
    for frame in 0..produced {
        for channel in 0..2 {
            assert_eq!(
                buffer[frame * 2 + channel],
                sample_at(frame as u64, channel),
                "frame {frame} channel {channel}"
            );
        }
    }
    assert_eq!(engine.position_frames(), produced as u64);
    assert_eq!(engine.description(), "null sink (manual pacing)");
}

#[test]
fn pause_stops_audio_and_position() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");
    pump_until_audio(&pump, 256, 2);

    engine.set_paused(true);
    assert!(engine.is_paused());
    let paused_position = engine.position_frames();

    let mut buffer = vec![0.0_f32; 512];
    assert_eq!(
        pump.pump_into(&mut buffer),
        0,
        "paused output must be silent"
    );
    assert!(buffer.iter().all(|sample| *sample == 0.0));
    assert_eq!(engine.position_frames(), paused_position);

    engine.set_paused(false);
    let (_, produced) = pump_until_audio(&pump, 128, 2);
    assert!(produced > 0);
    assert!(engine.position_frames() > paused_position);
}

#[test]
fn seek_rebases_the_position_and_the_audio() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");
    pump_until_audio(&pump, 256, 2);

    engine.seek(5_000).expect("seek");

    // The engine rebases the clock before the output callback drains the stale audio, so
    // wait for the new base and then pump: the first fill after that drains and acks.
    wait_until("the seek to rebase the clock", || {
        engine.position_frames() >= 5_000
    });

    let (buffer, produced) = pump_until_audio(&pump, 128, 2);
    assert!(produced > 0);

    // The audio must continue exactly at the requested frame.
    for frame in 0..produced {
        for channel in 0..2 {
            assert_eq!(
                buffer[frame * 2 + channel],
                sample_at(5_000 + frame as u64, channel),
                "frame {frame} channel {channel}"
            );
        }
    }
    assert_eq!(engine.position_frames(), 5_000 + produced as u64);
}

#[test]
fn source_end_is_reported() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 2_000)), 0, 1.0)
        .expect("open");

    let deadline = Instant::now() + TIMEOUT;
    let mut buffer = vec![0.0_f32; 1_024];
    while Instant::now() < deadline {
        if pump.pump_into(&mut buffer) == 0 && pump.pulled_frames() >= 2_000 {
            break;
        }
    }

    assert_eq!(
        wait_for_event(&engine, |event| matches!(event, EngineEvent::SourceEnded)),
        EngineEvent::SourceEnded
    );
}

#[test]
fn volume_scales_the_output() {
    let (engine, pump) = engine(48_000, 2);
    engine.set_volume(Volume::new(0.5));
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");

    let (buffer, produced) = pump_until_audio(&pump, 64, 2);

    for frame in 0..produced {
        for channel in 0..2 {
            let expected = sample_at(frame as u64, channel) * 0.5;
            assert!(
                (buffer[frame * 2 + channel] - expected).abs() < 1e-6,
                "frame {frame} channel {channel}"
            );
        }
    }
}

#[test]
fn panning_left_silences_the_right_channel() {
    let (engine, pump) = engine(48_000, 2);
    engine.set_pan(Pan::new(-1.0));
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");

    let (buffer, produced) = pump_until_audio(&pump, 64, 2);

    for frame in 0..produced {
        assert_eq!(buffer[frame * 2 + 1], 0.0, "right channel must be silent");
        assert_eq!(
            buffer[frame * 2],
            sample_at(frame as u64, 0),
            "left channel must be untouched"
        );
    }
}

#[test]
fn mono_sources_are_duplicated_to_stereo() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 1, 20_000)), 0, 1.0)
        .expect("open");

    let (buffer, produced) = pump_until_audio(&pump, 64, 2);

    for frame in 0..produced {
        let expected = sample_at(frame as u64, 0);
        assert_eq!(buffer[frame * 2], expected);
        assert_eq!(buffer[frame * 2 + 1], expected);
    }
}

#[test]
fn resampling_converts_the_rate_and_scales_the_position() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(44_100, 2, 44_100)), 0, 1.0)
        .expect("open");

    let (buffer, produced) = pump_until_audio(&pump, 4_096, 2);

    assert!(produced > 0);
    assert!(
        buffer.iter().all(|sample| sample.is_finite()),
        "resampled audio must be finite"
    );

    // The clock counts source frames, so 48 kHz output frames map back to 44.1 kHz. The
    // resampler's warm-up delay is not audible audio and is excluded from the position.
    let delay = engine.output_delay_frames();
    assert!(delay > 0, "resampling must report a delay");
    let expected = ((produced as u64).saturating_sub(delay) as f64 * 44_100.0 / 48_000.0) as u64;
    let reported = engine.position_frames();
    assert!(
        reported.abs_diff(expected) <= 64,
        "position {reported} should be close to {expected} (delay {delay})"
    );
}

#[test]
fn multichannel_sources_mix_to_stereo() {
    let (engine, _pump) = engine(48_000, 2);

    // Channel counts in 1..=8 are all mixable, so a five-channel source downmixes
    // to the stereo output instead of being rejected.
    engine
        .open(Box::new(TestDecoder::new(48_000, 5, 1_000)), 0, 1.0)
        .expect("five channels mix to stereo");

    engine.shutdown().expect("shutdown");
}

#[test]
fn decoder_failures_are_reported_as_events() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(
            Box::new(TestDecoder::failing_at(48_000, 2, 20_000, 1_000)),
            0,
            1.0,
        )
        .expect("open");

    let mut buffer = vec![0.0_f32; 1_024];
    let mut reported = None;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline && reported.is_none() {
        pump.pump_into(&mut buffer);
        while let Ok(event) = engine.events().try_recv() {
            if let EngineEvent::Error { message } = event {
                reported = Some(message);
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    let message = reported.expect("the engine must report the decoder failure");
    assert!(message.contains("injected failure"), "{message}");
}

#[test]
fn stop_silences_the_output() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");
    pump_until_audio(&pump, 256, 2);

    engine.stop().expect("stop");

    let mut buffer = vec![0.0_f32; 512];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        if pump.pump_into(&mut buffer) == 0 {
            assert!(buffer.iter().all(|sample| *sample == 0.0));
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("audio kept flowing after stop");
}

#[test]
fn draining_the_ring_reports_an_underrun() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 5_000_000)), 0, 1.0)
        .expect("open");
    pump_until_audio(&pump, 256, 2);

    // Ask for far more than the ring can hold so the callback has to insert silence.
    let mut buffer = vec![0.0_f32; 200_000 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        pump.pump_into(&mut buffer);
        if let Ok(event) = engine.events().try_recv()
            && matches!(event, EngineEvent::Underrun { .. })
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("no underrun was reported");
}

#[test]
fn shutdown_releases_the_engine() {
    let (engine, pump) = engine(48_000, 2);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");
    pump_until_audio(&pump, 64, 2);

    engine.shutdown().expect("shutdown");

    let mut buffer = vec![0.0_f32; 128];
    assert_eq!(pump.pump_into(&mut buffer), 0, "no audio after shutdown");
}

/// Starts an engine with a crossfade window of `fade_frames`.
fn fade_engine(sample_rate: u32, channels: u16, fade_frames: usize) -> (Engine, NullPump) {
    let mut cfg = config(sample_rate, channels);
    cfg.fade_frames = fade_frames;
    let (sink, pump) = NullSink::manual();
    let engine = Engine::start(Box::new(sink), cfg).expect("start");
    (engine, pump)
}

/// A sink that can be pulled from by a test.
trait TestPump {
    /// Pulls audio into `out` and returns the number of frames written.
    fn pull(&self, out: &mut [f32]) -> usize;
}

impl TestPump for NullPump {
    fn pull(&self, out: &mut [f32]) -> usize {
        self.pump_into(out)
    }
}

/// Pumps `frames` frames out of a null sink, returning the frames pumped.
fn pump_frames(pump: &NullPump, frames: usize) -> usize {
    let mut buffer = vec![0.0_f32; 4_096 * 2];
    let mut total = 0;
    let deadline = Instant::now() + TIMEOUT;
    while total < frames && Instant::now() < deadline {
        let produced = pump.pump_into(&mut buffer);
        if produced == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        total += produced;
    }
    total
}

/// Pumps until `predicate` matches an engine event, collecting every sample
/// pumped along the way.
///
/// With `drain`, pumping continues until the ring is empty once the event is
/// seen (for terminal events such as `SourceEnded`).
fn pump_until_event(
    engine: &Engine,
    pump: &impl TestPump,
    predicate: impl Fn(&EngineEvent) -> bool,
    drain: bool,
) -> Vec<f32> {
    let mut collected = Vec::new();
    let mut buffer = vec![0.0_f32; 4_096 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let produced = pump.pull(&mut buffer);
        if produced > 0 {
            collected.extend_from_slice(&buffer[..produced * 2]);
        }
        while let Ok(event) = engine.events().try_recv() {
            if predicate(&event) {
                if drain {
                    loop {
                        let produced = pump.pull(&mut buffer);
                        if produced == 0 {
                            break;
                        }
                        collected.extend_from_slice(&buffer[..produced * 2]);
                    }
                }
                return collected;
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for an engine event");
}

/// Pumps until the engine reports a device recovery and returns the reason.
fn pump_until_recovered(engine: &Engine, pump: &impl TestPump) -> String {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let mut buffer = vec![0.0_f32; 4_096 * 2];
        let _ = pump.pull(&mut buffer);
        while let Ok(event) = engine.events().try_recv() {
            if let EngineEvent::DeviceRecovered { reason } = event {
                return reason;
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for the device recovery");
}

fn rms(samples: &[f32]) -> f32 {
    let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
    (sum / samples.len() as f32).sqrt()
}

#[test]
fn crossfade_keeps_the_energy_constant() {
    let fade_frames = 32_768;
    let (engine, pump) = fade_engine(48_000, 2, fade_frames);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 60_000)), 0, 1.0)
        .expect("open");
    engine
        .open_next(
            Box::new(TestDecoder::with_offset(48_000, 2, 60_000, 1_000_000)),
            0,
        )
        .expect("open_next");

    let mut collected = pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceChanged),
        false,
    );
    // Drain the rest of the incoming track.
    collected.extend(pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceEnded),
        true,
    ));

    // Skip the first chunk: it may hold pre-fade audio produced before the
    // OpenNext command was processed. The fade window then covers the next
    // `fade_frames` frames; the remainder is the incoming track playing
    // alone, which serves as the constant-level baseline.
    let window_start = 1_024 * 2;
    let fade_window = &collected[window_start..window_start + fade_frames * 2];
    let baseline = &collected[window_start + fade_frames * 2..];
    let ratio = rms(fade_window) / rms(baseline);
    assert!(
        (ratio - 1.0).abs() < 0.01,
        "fade window RMS ratio {ratio} is outside 1% of the constant level"
    );
}

#[test]
fn a_crossfade_keeps_every_frame_of_the_incoming_track() {
    // The fade window is longer than the outgoing track has left, so the
    // outgoing track ends while the fade is still running.
    let fade_frames = 16_384;
    let mut cfg = config(48_000, 2);
    cfg.fade_frames = fade_frames;
    cfg.ring_frames = 2_048;
    let (sink, pump) = NullSink::manual();
    let engine = Engine::start(Box::new(sink), cfg).expect("start");

    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 60_000)), 0, 1.0)
        .expect("open");
    let before = u64::try_from(pump_frames(&pump, 45_000)).expect("frames fit in u64");

    engine
        .open_next(
            Box::new(TestDecoder::with_offset(48_000, 2, 20_000, 1_000_000)),
            0,
        )
        .expect("open_next");

    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceEnded),
        true,
    );

    // The incoming track plays to its end: no frame of it is dropped when
    // the outgoing track ends in the middle of the fade.
    let pulled = pump.pulled_frames();
    assert!(
        pulled >= before + 20_000,
        "pulled {pulled} frames, expected at least {}",
        before + 20_000
    );
}

#[test]
fn open_next_with_a_short_track_plays_the_current_out() {
    let (engine, pump) = fade_engine(48_000, 2, 8_192);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");
    engine
        .open_next(Box::new(TestDecoder::new(48_000, 2, 1_000)), 0)
        .expect("open_next");

    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceEnded),
        true,
    );
    // Only the current track's frames: the short next track never faded in.
    let pulled = pump.pulled_frames();
    assert!(
        (19_900..=20_000).contains(&pulled),
        "pulled {pulled} frames"
    );
}

#[test]
fn open_next_with_a_failing_decoder_plays_the_current_out() {
    let (engine, pump) = fade_engine(48_000, 2, 8_192);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 20_000)), 0, 1.0)
        .expect("open");
    engine
        .open_next(
            Box::new(TestDecoder::new(48_000, 2, 20_000).failing_seek()),
            1,
        )
        .expect("open_next");

    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::Error { .. }),
        false,
    );
    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceEnded),
        true,
    );
    let pulled = pump.pulled_frames();
    assert!(
        (19_900..=20_000).contains(&pulled),
        "pulled {pulled} frames"
    );
}

/// Shared state of the flaky sink used by the device-recovery tests.
#[derive(Default)]
struct FlakyInner {
    source: Mutex<Option<Box<dyn AudioSource>>>,
    /// Number of upcoming `start` calls that must fail.
    fail_starts: AtomicU32,
    /// Whether the next `take_error` reports a device failure.
    error_pending: AtomicBool,
    /// Number of successful starts.
    starts: AtomicU32,
}

/// A sink that can be told to fail, so device recovery can be exercised.
struct FlakySink {
    inner: Arc<FlakyInner>,
}

/// Pulls audio from a [`FlakySink`].
struct FlakyPump {
    inner: Arc<FlakyInner>,
}

impl FlakyPump {
    /// Pulls audio until `frames` frames arrived, returning the frames pulled.
    fn pump_frames(&self, frames: usize, channels: usize) -> usize {
        let mut buffer = vec![0.0_f32; frames * channels];
        let mut total = 0;
        let deadline = Instant::now() + TIMEOUT;
        while total < frames && Instant::now() < deadline {
            let produced = self.pull(&mut buffer);
            if produced == 0 {
                std::thread::sleep(Duration::from_millis(2));
            }
            total += produced;
        }
        total
    }
}

impl TestPump for FlakyPump {
    fn pull(&self, out: &mut [f32]) -> usize {
        let mut guard = self.inner.source.lock().expect("flaky sink mutex poisoned");
        match guard.as_mut() {
            Some(source) => source.fill(out),
            None => 0,
        }
    }
}

impl OutputSink for FlakySink {
    fn open(&mut self, _config: SinkConfig) -> Result<(), OutputError> {
        Ok(())
    }

    fn start(&mut self, source: Box<dyn AudioSource>) -> Result<(), OutputError> {
        if self.inner.fail_starts.load(Ordering::SeqCst) > 0 {
            self.inner.fail_starts.fetch_sub(1, Ordering::SeqCst);
            return Err(OutputError::Stream("injected start failure".to_owned()));
        }
        *self.inner.source.lock().expect("flaky sink mutex poisoned") = Some(source);
        self.inner.starts.fetch_add(1, Ordering::SeqCst);
        // A real device starts its callback right away: pull once, so the
        // fresh ring sees the epoch of the recovery.
        let mut buffer = [0.0_f32; 2];
        let mut guard = self.inner.source.lock().expect("flaky sink mutex poisoned");
        if let Some(source) = guard.as_mut() {
            let _ = source.fill(&mut buffer);
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        *self.inner.source.lock().expect("flaky sink mutex poisoned") = None;
        Ok(())
    }

    fn latency_frames(&self) -> u64 {
        0
    }

    fn description(&self) -> String {
        "flaky sink".to_owned()
    }

    fn take_error(&mut self) -> Option<OutputError> {
        if self.inner.error_pending.swap(false, Ordering::SeqCst) {
            Some(OutputError::Stream("injected device failure".to_owned()))
        } else {
            None
        }
    }
}

/// Starts an engine on a flaky sink and returns the engine, the pump and the
/// shared sink state.
fn flaky_engine(fade_frames: usize) -> (Engine, FlakyPump, Arc<FlakyInner>) {
    flaky_engine_with_ring(fade_frames, 16_384)
}

/// Starts an engine on a flaky sink with a ring of `ring_frames` frames.
fn flaky_engine_with_ring(
    fade_frames: usize,
    ring_frames: usize,
) -> (Engine, FlakyPump, Arc<FlakyInner>) {
    let inner = Arc::new(FlakyInner::default());
    let sink = Box::new(FlakySink {
        inner: Arc::clone(&inner),
    });
    let pump = FlakyPump {
        inner: Arc::clone(&inner),
    };
    let mut cfg = config(48_000, 2);
    cfg.fade_frames = fade_frames;
    cfg.ring_frames = ring_frames;
    let engine = Engine::start(sink, cfg).expect("start");
    (engine, pump, inner)
}

#[test]
fn device_failure_recovers_and_resumes_playback() {
    let (engine, pump, inner) = flaky_engine(0);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 60_000)), 0, 1.0)
        .expect("open");
    assert!(pump.pump_frames(4_096, 2) > 0);
    // A seek starts a new epoch, so the ring the recovery installs starts
    // in an epoch it has already seen.
    engine.seek(5_000).expect("seek");
    wait_until("the seek to rebase the clock", || {
        engine.position_frames() >= 5_000
    });
    assert!(pump.pump_frames(4_096, 2) > 0);
    let before = engine.position_frames();

    // The first two restarts fail; the third succeeds.
    inner.fail_starts.store(2, Ordering::SeqCst);
    inner.error_pending.store(true, Ordering::SeqCst);

    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::DeviceRecovered { .. }),
        false,
    );
    let after = engine.position_frames();
    assert!(
        after + 1_024 >= before,
        "the position went backwards: {before} -> {after}"
    );
    // Playback continues after the recovery.
    assert!(pump.pump_frames(4_096, 2) > 0);
    assert!(engine.position_frames() > after);
}

#[test]
fn device_failure_that_never_recovers_stops_playback() {
    let (engine, pump, inner) = flaky_engine(0);
    engine
        .open(Box::new(TestDecoder::new(48_000, 2, 60_000)), 0, 1.0)
        .expect("open");
    assert!(pump.pump_frames(4_096, 2) > 0);

    // Every restart fails.
    inner.fail_starts.store(5, Ordering::SeqCst);
    inner.error_pending.store(true, Ordering::SeqCst);

    wait_for_event(&engine, |event| matches!(event, EngineEvent::Error { .. }));

    let position = engine.position_frames();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        engine.position_frames(),
        position,
        "playback continued after the recovery attempts were exhausted"
    );
}

#[test]
fn device_failure_during_a_crossfade_reports_an_unseekable_incoming_track() {
    let fade_frames = 32_768;
    let track_frames = 60_000;
    let (engine, pump, inner) = flaky_engine_with_ring(fade_frames, 2_048);
    let incoming_log = Arc::new(DecoderLog::default());

    engine
        .open(Box::new(TestDecoder::new(48_000, 2, track_frames)), 0, 1.0)
        .expect("open");
    // The incoming track cannot be seeked, like a live stream in a playlist
    // crossfade.
    engine
        .open_next(
            Box::new(
                TestDecoder::with_offset(48_000, 2, track_frames, 1_000_000)
                    .failing_seek()
                    .with_log(Arc::clone(&incoming_log)),
            ),
            0,
        )
        .expect("open_next");

    assert!(pump.pump_frames(20_000, 2) > 0);

    inner.error_pending.store(true, Ordering::SeqCst);

    let reason = pump_until_recovered(&engine, &pump);
    assert!(
        reason.contains("could not be resynchronised"),
        "the recovery must report the incoming track: {reason}"
    );

    // The engine tried to put the incoming track back where the device left
    // it, and the track keeps playing from where it is.
    //
    // The track is not played twice: the engine seeks the track back to the
    // position the device heard and never to the start of the track. The
    // number of produced frames cannot prove that — the decoder caps its
    // output at the length of the track — so the seeks are the evidence.
    let seeks = incoming_log.seeks();
    assert!(
        !seeks.is_empty() && seeks.iter().all(|seek| *seek > 0),
        "the incoming track was played from the start again: {seeks:?}"
    );

    // The track plays on after the recovery.
    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceEnded),
        true,
    );
}

#[test]
fn device_failure_reports_an_unseekable_current_track() {
    let (engine, pump, inner) = flaky_engine(0);
    // The current track cannot be seeked, like a live stream.
    engine
        .open(
            Box::new(TestDecoder::new(48_000, 2, 60_000).failing_seek()),
            0,
            1.0,
        )
        .expect("open");
    assert!(pump.pump_frames(4_096, 2) > 0);

    inner.error_pending.store(true, Ordering::SeqCst);

    let reason = pump_until_recovered(&engine, &pump);
    assert!(
        reason.contains("the current track could not be resynchronised"),
        "the recovery must report the current track: {reason}"
    );
}

#[test]
fn device_failure_during_a_crossfade_resyncs_the_incoming_track() {
    let fade_frames = 32_768;
    let track_frames = 60_000;
    // A small ring keeps the decode thread close to the device, so the
    // recovery happens in the middle of the fade.
    let (engine, pump, inner) = flaky_engine_with_ring(fade_frames, 2_048);
    let outgoing_log = Arc::new(DecoderLog::default());
    let incoming_log = Arc::new(DecoderLog::default());

    engine
        .open(
            Box::new(TestDecoder::new(48_000, 2, track_frames).with_log(Arc::clone(&outgoing_log))),
            0,
            1.0,
        )
        .expect("open");
    engine
        .open_next(
            Box::new(
                TestDecoder::with_offset(48_000, 2, track_frames, 1_000_000)
                    .with_log(Arc::clone(&incoming_log)),
            ),
            0,
        )
        .expect("open_next");

    // Let the fade run for a while, so the incoming track is half way in.
    assert!(pump.pump_frames(20_000, 2) > 0);
    let produced_before = incoming_log.produced();

    inner.error_pending.store(true, Ordering::SeqCst);

    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::DeviceRecovered { .. }),
        false,
    );

    // The incoming track was resynchronised at its own position: it
    // continues where the device left off, not at its start.
    let seeks = incoming_log.seeks();
    assert!(
        !seeks.is_empty(),
        "the incoming track was not resynchronised"
    );
    assert!(
        seeks.iter().all(|seek| *seek > 0),
        "the incoming track was played from the start again: {seeks:?}"
    );
    let resumed = *seeks.last().expect("the incoming track was resynchronised");
    assert!(
        resumed <= produced_before + 4_096,
        "the incoming track resumed past its own position: {resumed} of {produced_before}"
    );
    assert!(
        produced_before.saturating_sub(resumed) <= 8_192,
        "the incoming track resumed too far back: {resumed} of {produced_before}"
    );

    // A second failure during the same fade must not restart the incoming
    // track either.
    inner.error_pending.store(true, Ordering::SeqCst);
    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::DeviceRecovered { .. }),
        false,
    );
    let seeks = incoming_log.seeks();
    assert!(
        seeks.len() >= 2,
        "the incoming track was not resynchronised twice: {seeks:?}"
    );
    assert!(
        seeks.iter().all(|seek| *seek > 0),
        "the incoming track was played from the start again: {seeks:?}"
    );
    let last = seeks.last().expect("the incoming track was resynchronised");
    let previous = seeks[seeks.len() - 2];
    assert!(
        *last >= previous,
        "the incoming track resumed before its own position: {last} of {previous}"
    );

    // The fade survived the recovery, so the incoming track is promoted when
    // the fade ends and plays to its end.
    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceChanged),
        false,
    );
    pump_until_event(
        &engine,
        &pump,
        |event| matches!(event, EngineEvent::SourceEnded),
        true,
    );

    // The incoming track was played once, not twice.
    let produced = incoming_log.produced();
    assert!(
        produced <= track_frames + 8_192,
        "the incoming track produced {produced} frames, more than its {track_frames} frames"
    );

    // The fade was not restarted: the outgoing track stopped with it.
    let outgoing = outgoing_log.produced();
    assert!(
        outgoing < u64::try_from(fade_frames).expect("the fade fits in u64") + 8_192,
        "the crossfade restarted: the outgoing track produced {outgoing} frames"
    );
}
