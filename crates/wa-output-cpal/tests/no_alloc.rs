//! Proof that the real-time callback body performs no allocation.
//!
//! The global allocator installed here aborts the process when anything allocates while
//! [`assert_no_alloc`] is active, so this test fails loudly rather than silently measuring
//! the wrong thing. It drives [`wa_output_cpal::fill_output`] — the body the cpal callback
//! runs on the audio thread — over the ring the engine fills, so the shipped code is what
//! is asserted.

#![allow(missing_docs)]

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use wa_audio::{AudioSource, RingConsumer, audio_ring};

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

/// A sink-side source that only pulls from the ring, like the engine's real-time source.
struct RingPuller {
    consumer: RingConsumer,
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
fn the_callback_body_does_not_allocate() {
    // The ring is as large as the engine's, so a steady-state pull finds audio.
    let (mut producer, consumer) = audio_ring(16_384 * 2);
    let mut source = RingPuller {
        consumer,
        channels: 2,
    };
    let mut buffer = vec![0.0_f32; 1_024 * 2];
    // A ramp, so that a body that copied nothing is visible in the buffer.
    let ramp: Vec<f32> = (0..16_384 * 2)
        .map(|index| (index + 1) as f32 / 32_768.0)
        .collect();
    producer.push(&ramp);

    // The body moves the queued samples into the device buffer.
    wa_output_cpal::fill_output(&mut source, &mut buffer);
    assert_eq!(
        buffer.as_slice(),
        &ramp[..1_024 * 2],
        "the callback body did not copy the ring into the buffer"
    );

    // Pulling again stays allocation-free.
    assert_no_alloc(|| {
        for _ in 0..64 {
            wa_output_cpal::fill_output(&mut source, &mut buffer);
        }
    });
}
