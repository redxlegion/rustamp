//! Output callback benchmark.
//!
//! The benchmark measures the ring pop the real-time callback performs: the
//! callback copies the queued samples into the device buffer and nothing else.
//!
//! The ring is filled by the decode thread in the real engine. The benchmark
//! imitates that with an untimed refill before every measured group of pops,
//! so the measurement covers the pop alone. The pops of a group are timed
//! together, which keeps the clock overhead below half a per cent of the
//! result.
//!
//! The ring of a group is a megabyte, while the ring of the engine holds 32 768
//! samples (128 KiB). Both are far larger than the cache, so a pop reads
//! samples that the refill wrote a moment ago: the copy comes out of the cache
//! hierarchy rather than out of the store buffer.

#![forbid(unsafe_code)]
// The criterion macros generate an undocumented entry point, which the
// workspace lint would otherwise report.
#![allow(missing_docs)]

use std::time::{Duration, Instant};

use criterion::{Criterion, Throughput, black_box, criterion_group, criterion_main};
use wa_audio::audio_ring;

/// The number of samples one callback period holds: 512 stereo frames.
const POP_SAMPLES: usize = 1_024;

/// The number of pops that are timed together.
///
/// The group is large enough that the two clock calls around it stay below
/// half a per cent of the measured time.
const POPS_PER_GROUP: usize = 256;

/// The deterministic content the ring is filled with.
fn samples(count: usize) -> Vec<f32> {
    (0..count)
        .map(|index| ((index % 512) as f32 / 512.0) * 2.0 - 1.0)
        .collect()
}

/// Benchmarks the ring pop the output callback performs.
fn callback(c: &mut Criterion) {
    let mut group = c.benchmark_group("callback");

    let refill = samples(POPS_PER_GROUP * POP_SAMPLES);
    let mut out = [0.0_f32; POP_SAMPLES];

    group.throughput(Throughput::Bytes((POP_SAMPLES * size_of::<f32>()) as u64));
    group.bench_function("ring_pop", |b| {
        b.iter_custom(|iters| {
            let (mut producer, mut consumer) = audio_ring(refill.len());
            let mut total = Duration::ZERO;
            let mut measured = 0_u64;

            while measured < iters {
                let count = u64::try_from(POPS_PER_GROUP)
                    .expect("the group size fits into a u64")
                    .min(iters - measured);
                let pops = usize::try_from(count).expect("the iteration count fits into a usize");

                // The decode thread refills the ring; the refill is not part of
                // the callback's work and is not measured.
                let pushed = producer.push(&refill[..pops * POP_SAMPLES]);
                assert_eq!(
                    pushed,
                    pops * POP_SAMPLES,
                    "the ring must hold every sample"
                );

                let start = Instant::now();
                let mut popped = 0_usize;
                for _ in 0..pops {
                    popped += consumer.pop(&mut out);
                }
                total += start.elapsed();

                // The check and the hand-off of the buffer stay outside the
                // timed region: the measurement covers the pop alone.
                assert_eq!(
                    popped,
                    pops * POP_SAMPLES,
                    "every pop must move one device period"
                );
                // The samples are never read, so the buffer is handed to an
                // opaque consumer: without that the copy could be elided.
                black_box(&mut out);
                measured += count;
            }

            total
        });
    });

    group.finish();
}

criterion_group!(benches, callback);
criterion_main!(benches);
