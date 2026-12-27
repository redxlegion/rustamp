//! Decode throughput benchmarks.
//!
//! The benchmarks decode the committed 1 s stereo chirp fixture in a lossless
//! (FLAC) and a lossy (MP3) container. The fixtures are read into memory once, so
//! the measurement covers container detection and decoding but no file I/O.

// The criterion macros generate an undocumented entry point, which the
// workspace lint would otherwise report.
#![allow(missing_docs)]

use std::path::{Path, PathBuf};

use criterion::{Criterion, Throughput, black_box, criterion_group, criterion_main};

/// The fixtures the benchmarks decode, one per container.
const FIXTURES: [&str; 2] = ["chirp_44100_stereo.flac", "chirp_44100_stereo.mp3"];

/// Frames decoded per read.
const READ_FRAMES: usize = 4_096;

/// Returns the path of the committed fixture `name`.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// Decodes `bytes` to the end of the stream and returns the number of frames.
///
/// # Panics
///
/// Panics when the bytes do not decode; a benchmark over a broken fixture would
/// measure the error path instead of the decoder.
fn decode_frames(bytes: &[u8]) -> usize {
    let mut decoder = wa_codec::open_bytes(bytes).expect("the fixture must open");
    let mut buffer = vec![0.0_f32; READ_FRAMES * 2];

    let mut frames = 0;
    loop {
        match decoder.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => frames += read,
            Err(err) => panic!("the fixture must decode to the end: {err}"),
        }
    }

    frames
}

/// The container name of `fixture`, used as the benchmark name.
fn container_name(name: &str) -> &str {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or(name)
}

/// Benchmarks the decode throughput of every fixture container.
fn decode(c: &mut Criterion) {
    let mut group = c.benchmark_group("decode");

    for name in FIXTURES {
        let bytes = std::fs::read(fixture(name)).expect("the fixture must be readable");
        let frames = decode_frames(&bytes);

        group.throughput(Throughput::Elements(frames as u64));
        group.bench_function(container_name(name), |b| {
            b.iter(|| black_box(decode_frames(black_box(&bytes))));
        });
    }

    group.finish();
}

criterion_group!(benches, decode);
criterion_main!(benches);
