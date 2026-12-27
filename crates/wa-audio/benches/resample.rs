//! Resampler benchmark.
//!
//! The benchmark runs the resampler stage at 44 100 Hz to 48 000 Hz — the
//! conversion a 44.1 kHz stream needs on a 48 kHz device — over one chunk of
//! interleaved stereo audio.
//!
//! The resampler carries state between chunks, so the state is reset before
//! every chunk and the measurement covers the reset with it. The reset is
//! cheap: measured on its own, in a separate micro-measurement of
//! `ResamplerStage::reset`, it costs about 280 ns against the roughly 20 µs of
//! a chunk, which is about 1.4 % of the reported figure.

#![forbid(unsafe_code)]
// The criterion macros generate an undocumented entry point, which the
// workspace lint would otherwise report.
#![allow(missing_docs)]

use criterion::{Criterion, Throughput, black_box, criterion_group, criterion_main};
use wa_audio::ResamplerStage;

/// The input rate of the conversion.
const INPUT_RATE: u32 = 44_100;

/// The output rate of the conversion.
const OUTPUT_RATE: u32 = 48_000;

/// The channel count of the conversion.
const CHANNELS: u16 = 2;

/// Builds a deterministic interleaved input of `frames` frames.
///
/// The signal is a sawtooth: it costs nothing to generate and is exactly
/// reproducible, so the measurement does not depend on a trigonometry library.
fn input(frames: usize) -> Vec<f32> {
    (0..frames * usize::from(CHANNELS))
        .map(|index| ((index % 512) as f32 / 512.0) * 2.0 - 1.0)
        .collect()
}

/// Benchmarks the 44 100 Hz to 48 000 Hz conversion.
fn resample(c: &mut Criterion) {
    let mut group = c.benchmark_group("resample");

    let mut stage = ResamplerStage::new(INPUT_RATE, OUTPUT_RATE, CHANNELS).expect("resampler");
    let input_frames = stage.input_frames();
    let samples = input(input_frames);
    let mut out = vec![0.0_f32; stage.output_capacity() * usize::from(CHANNELS)];

    group.throughput(Throughput::Elements(input_frames as u64));
    group.bench_function("44100_to_48000", |b| {
        b.iter(|| {
            // The resampler carries state between chunks, so it is reset to
            // keep every iteration comparable.
            stage.reset();
            let written = stage
                .process(black_box(&samples), input_frames, black_box(&mut out))
                .expect("the resampler must accept the chunk");
            black_box(written)
        });
    });

    group.finish();
}

criterion_group!(benches, resample);
criterion_main!(benches);
