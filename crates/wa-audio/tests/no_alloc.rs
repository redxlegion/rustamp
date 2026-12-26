//! Proof that the audio path performs no allocation in steady state.
//!
//! The global allocator installed here aborts the process when anything allocates while
//! [`assert_no_alloc`] is active, so this test fails loudly rather than silently measuring
//! the wrong thing. It covers the stages that run while audio is playing: decoding into
//! the session, resampling, channel mixing, gain, the ring buffer and the sink callback.
//!
//! The engine test drives the whole engine: the decode thread stretches the audio with the
//! WSOLA and mixes two tracks into each other, while the callback pulls from the ring.
//! Only the pull is asserted; the decode-thread work is allowed to allocate and stays
//! outside the asserted region.

#![allow(clippy::cast_possible_truncation)]

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wa_audio::{
    AudioSource, ChannelMix, Engine, EngineConfig, EngineEvent, Gain, OutputError, OutputSink,
    ResamplerStage, SinkConfig, audio_ring,
};
use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::StreamFormat;

/// How long the tests wait for the engine to make progress.
///
/// The crossfade costs a few seconds of decode-thread work, and a loaded CI machine is
/// slower than a development one, so the deadline is generous: it bounds a hang, it is
/// not the test's working time.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Level both tracks carry during the crossfade.
///
/// The two tracks carry the same level on purpose: the crossfade sums them with
/// complementary sine and cosine gains, so two tracks at the same level mix to
/// `level * sqrt(2)` in the middle of the fade. The test does not rely on those numbers
/// though. It measures the peak a single track reaches and asks the mixed peak to beat
/// it by [`MIX_MARGIN`], so the detection follows the chain instead of a hardcoded
/// level.
const TRACK_LEVEL: f32 = 0.5;

/// How much louder the mixed audio has to be than a single track.
///
/// A single track keeps a flat level, so a mixer that does not sum the two leaves the
/// peak unchanged to within a rounding error. The crossfade sums the tracks with
/// equal-power gains, which takes the middle of the fade to `sqrt(2)` times the level of
/// one track. The margin sits well clear of the flat level and well below that:
/// measured, the mixer reaches 1.41 times the single-track peak.
const MIX_MARGIN: f32 = 1.1;

/// The least audio the first track plays alone before the crossfade starts.
///
/// A pull accumulates its peak over the whole burst, so the measured window covers at
/// least this many frames. The baseline has to cover the start-up transient of the
/// time-stretch and resampling stages, so the measured peak is the loudest a single
/// track ever reaches.
const BASELINE_FRAMES: usize = 8_192;

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

struct ConstantDecoder {
    format: StreamFormat,
    position: u64,
    total: u64,
    info: DecoderInfo,
    /// Level every decoded sample carries.
    level: f32,
}

impl ConstantDecoder {
    fn new(sample_rate: u32, channels: u16, total: u64) -> Self {
        Self::with_level(sample_rate, channels, total, 0.25)
    }

    /// A decoder whose samples all carry `level`.
    ///
    /// Two decoders at the same level make the crossfade visible in the mixed audio:
    /// the mixer sums them louder than either track alone.
    fn with_level(sample_rate: u32, channels: u16, total: u64, level: f32) -> Self {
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
            level,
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
        for sample in &mut out[..frames * channels] {
            *sample = self.level;
        }
        self.position += frames as u64;
        Ok(frames)
    }

    fn seek(&mut self, frame: u64, _mode: SeekMode) -> Result<u64, CodecError> {
        self.position = frame.min(self.total);
        Ok(self.position)
    }
}

/// A sink-side source that only pulls from the ring, like the engine's real-time source.
struct RingPuller {
    consumer: wa_audio::RingConsumer,
    channels: u16,
}

/// A sink that hands the engine's real-time source to the test thread.
///
/// The engine calls [`OutputSink::start`] on its decode thread; a device backend pulls
/// from the source it receives there. This sink passes the source on, so the test
/// drives the engine's own real-time path instead of a copy of it.
struct SourceSink {
    source: mpsc::Sender<Box<dyn AudioSource>>,
}

impl OutputSink for SourceSink {
    fn open(&mut self, _config: SinkConfig) -> Result<(), OutputError> {
        Ok(())
    }

    fn start(&mut self, source: Box<dyn AudioSource>) -> Result<(), OutputError> {
        self.source
            .send(source)
            .map_err(|_| OutputError::Stream("the test dropped the source".to_owned()))
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn latency_frames(&self) -> u64 {
        0
    }

    fn description(&self) -> String {
        "test source sink".to_owned()
    }

    fn take_error(&mut self) -> Option<OutputError> {
        None
    }
}

impl AudioSource for RingPuller {
    fn channels(&self) -> u16 {
        self.channels
    }

    fn fill(&mut self, out: &mut [f32]) -> usize {
        let popped = self.consumer.pop(out);
        out[popped..].fill(0.0);
        popped / usize::from(self.channels)
    }
}

#[test]
fn steady_state_audio_path_does_not_allocate() {
    let mut session = wa_audio::Session::new(
        Box::new(ConstantDecoder::new(44_100, 2, 1_000_000)),
        StreamFormat::new(48_000, 2).expect("valid format"),
        0,
        1.0,
    )
    .expect("session");

    let mut mix_buffer = vec![0.0_f32; 4_096 * 2];
    let (mut producer, consumer) = audio_ring(16_384 * 2);
    let mut source = RingPuller {
        consumer,
        channels: 2,
    };
    let mut callback_buffer = vec![0.0_f32; 1_024 * 2];
    let gain = Gain::new(0.5, -0.25);

    assert_no_alloc(|| {
        for _ in 0..64 {
            let frames = session.produce(&mut mix_buffer, gain).expect("produce");
            producer.push(&mix_buffer[..frames * 2]);
            source.fill(&mut callback_buffer);
        }
    });
}

/// Pulls from the source and records the loudest sample it produced.
///
/// The pull is the engine's real-time callback body, so it is asserted allocation-free.
/// The cpal wrapper that calls into the engine is covered by `wa-output-cpal`'s own
/// test; this one drives the engine's own ring source.
fn pull(source: &mut dyn AudioSource, buffer: &mut [f32], peak: &mut f32) -> usize {
    let mut pulled = 0_usize;
    assert_no_alloc(|| {
        for _ in 0..64 {
            let got = source.fill(buffer);
            pulled += got;
            let loudest = buffer[..got * 2]
                .iter()
                .fold(0.0_f32, |loudest, sample| loudest.max(sample.abs()));
            if loudest > *peak {
                *peak = loudest;
            }
        }
    });
    pulled
}

/// The callback path must stay allocation-free while the engine's chain feeds it.
///
/// The time-stretch stage and the crossfade mixer run on the decode thread, where
/// allocation is allowed; the callback only pulls from the ring. The fade window is
/// longer than the ring holds, so the crossfade cannot finish before the callback
/// has pulled a good part of it.
#[test]
fn the_callback_path_does_not_allocate_while_a_stretched_track_crossfades() {
    let output = StreamFormat::new(48_000, 2).expect("valid format");
    let mut config = EngineConfig::new(output);
    // The fade window is longer than the ring holds, so the crossfade cannot finish
    // before the callback has pulled a good part of it.
    config.fade_frames = 16_384;
    config.ring_frames = 8_192;
    let (sender, receiver) = mpsc::channel();
    let engine =
        Engine::start(Box::new(SourceSink { source: sender }), config).expect("engine starts");

    // Speed 1.25 keeps the time-stretch stage in the chain.
    engine
        .open(
            Box::new(ConstantDecoder::with_level(
                44_100,
                2,
                1_000_000,
                TRACK_LEVEL,
            )),
            0,
            1.25,
        )
        .expect("open");

    let mut source = receiver
        .recv_timeout(TIMEOUT)
        .expect("the sink never received the source");

    let mut buffer = vec![0.0_f32; 1_024 * 2];

    // The first track plays on its own first. Its peak is the baseline the mixed
    // audio has to beat, so the detection follows the chain instead of a hardcoded
    // level.
    let mut single_peak = 0.0_f32;
    let mut frames = 0_usize;
    let baseline_deadline = Instant::now() + TIMEOUT;
    while frames < BASELINE_FRAMES && Instant::now() < baseline_deadline {
        let pulled = pull(&mut *source, &mut buffer, &mut single_peak);
        frames += pulled;
        if pulled == 0 {
            // The decode thread is still working; wait for it instead of spinning.
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(single_peak > 0.0, "the callback never received audio");

    // The second track starts the crossfade into the first. The mixer sums the two
    // with equal-power gains, so the mixed audio is louder than either track alone.
    engine
        .open_next(
            Box::new(ConstantDecoder::with_level(
                44_100,
                2,
                1_000_000,
                TRACK_LEVEL,
            )),
            0,
        )
        .expect("open_next");

    let mut mixed_peak = 0.0_f32;
    let mut crossfaded = false;
    let fade_deadline = Instant::now() + TIMEOUT;
    while !(crossfaded && mixed_peak > single_peak * MIX_MARGIN) && Instant::now() < fade_deadline {
        let pulled = pull(&mut *source, &mut buffer, &mut mixed_peak);
        if pulled == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        while let Ok(event) = engine.events().try_recv() {
            if matches!(event, EngineEvent::SourceChanged) {
                crossfaded = true;
            }
        }
    }

    assert!(crossfaded, "the crossfade never completed");
    assert!(
        mixed_peak > single_peak * MIX_MARGIN,
        "the crossfade mixer never mixed the two tracks: the mixed peak {mixed_peak} \
         does not beat the single-track peak {single_peak} by the required margin"
    );
}

#[test]
fn resampling_does_not_allocate() {
    let mut resampler = ResamplerStage::new(44_100, 48_000, 2).expect("resampler");
    let input = vec![0.25_f32; resampler.input_frames() * 2];
    let mut output = vec![0.0_f32; resampler.output_capacity() * 2];
    let frames = resampler.input_frames();

    assert_no_alloc(|| {
        for _ in 0..32 {
            resampler
                .process(&input, frames, &mut output)
                .expect("process");
        }
    });
}

#[test]
fn channel_mixing_and_gain_do_not_allocate() {
    let mix = ChannelMix::new(1, 2).expect("mix");
    let input = vec![0.25_f32; 1_024];
    let mut output = vec![0.0_f32; 1_024 * 2];
    let gain = Gain::new(0.5, 0.0);

    assert_no_alloc(|| {
        for _ in 0..32 {
            let frames = mix.apply(&input, &mut output);
            gain.apply(&mut output[..frames * 2], 2);
        }
    });
}

#[test]
fn the_audio_path_stays_allocation_free_with_a_processor() {
    use wa_dsp::{Equalizer, EqualizerHandle, EqualizerSettings};

    let output = StreamFormat::new(48_000, 2).expect("valid format");
    let mut session = wa_audio::Session::new(
        Box::new(ConstantDecoder::new(44_100, 2, 1_000_000)),
        output,
        0,
        1.0,
    )
    .expect("session");

    let mut bands = [0.0_f32; 10];
    bands[4] = 6.0;
    let handle = EqualizerHandle::new(EqualizerSettings {
        enabled: true,
        preamp_db: -3.0,
        bands_db: bands,
    });
    let mut equalizer = Equalizer::new(&handle);

    let mut mix_buffer = vec![0.0_f32; 4_096 * 2];
    let (mut producer, consumer) = audio_ring(16_384 * 2);
    let mut source = RingPuller {
        consumer,
        channels: 2,
    };
    let mut callback_buffer = vec![0.0_f32; 1_024 * 2];
    let (mut tap, _tap_consumer) = rtrb::RingBuffer::<f32>::new(48_000);
    let gain = Gain::new(0.5, -0.25);

    assert_no_alloc(|| {
        for _ in 0..64 {
            let frames = session.produce(&mut mix_buffer, gain).expect("produce");
            let samples = &mut mix_buffer[..frames * 2];
            equalizer.process(samples, output);
            for frame in samples.as_chunks::<2>().0 {
                // The tap drops samples when it is full; that must not allocate either.
                let _ = tap.push(f32::midpoint(frame[0], frame[1]));
            }
            producer.push(samples);
            source.fill(&mut callback_buffer);
        }
    });
}
