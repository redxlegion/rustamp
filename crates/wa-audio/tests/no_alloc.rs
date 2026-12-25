//! Proof that the audio path performs no allocation in steady state.
//!
//! The global allocator installed here aborts the process when anything allocates while
//! [`assert_no_alloc`] is active, so this test fails loudly rather than silently measuring
//! the wrong thing. It covers the stages that run while audio is playing: decoding into
//! the session, resampling, channel mixing, gain, the ring buffer and the sink callback.

#![allow(clippy::cast_possible_truncation)]

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use wa_audio::{AudioSource, ChannelMix, Gain, ResamplerStage, audio_ring};
use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::StreamFormat;

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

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
        for sample in &mut out[..frames * channels] {
            *sample = 0.25;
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
