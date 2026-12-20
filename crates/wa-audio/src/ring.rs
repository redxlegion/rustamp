//! Lock-free single-producer/single-consumer ring of interleaved samples.
//!
//! The ring is the only data path between the decode thread and the output callback. It is
//! allocated once per engine, never grows, and both sides use bulk operations so no
//! allocation or locking happens on the real-time path.

use rtrb::{Consumer, Producer, RingBuffer};

/// Producer side of the audio ring (decode thread).
pub struct RingProducer {
    inner: Producer<f32>,
}

impl RingProducer {
    /// Pushes as many samples as currently fit and returns how many were accepted.
    pub fn push(&mut self, samples: &[f32]) -> usize {
        let (pushed, _remaining) = self.inner.push_partial_slice(samples);
        pushed.len()
    }

    /// Returns the number of samples that can be pushed right now.
    pub fn available(&self) -> usize {
        self.inner.slots()
    }

    /// Returns the total capacity in samples.
    pub fn capacity(&self) -> usize {
        self.inner.buffer().capacity()
    }
}

impl std::fmt::Debug for RingProducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingProducer")
            .field("capacity", &self.capacity())
            .field("available", &self.available())
            .finish_non_exhaustive()
    }
}

/// Consumer side of the audio ring (output callback).
pub struct RingConsumer {
    inner: Consumer<f32>,
}

impl RingConsumer {
    /// Pops as many samples as are available into `out` and returns how many were copied.
    pub fn pop(&mut self, out: &mut [f32]) -> usize {
        let (popped, _remaining) = self.inner.pop_partial_slice(out);
        popped.len()
    }

    /// Returns the number of samples currently queued.
    pub fn available(&self) -> usize {
        self.inner.slots()
    }

    /// Drops everything currently queued and returns how many samples were discarded.
    ///
    /// Used when a seek or a source change invalidates audio that is already queued.
    pub fn discard(&mut self) -> usize {
        let mut scratch = [0.0_f32; 512];
        let mut dropped = 0;
        loop {
            let count = self.pop(&mut scratch);
            if count == 0 {
                return dropped;
            }
            dropped += count;
        }
    }
}

impl std::fmt::Debug for RingConsumer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingConsumer")
            .field("available", &self.available())
            .finish_non_exhaustive()
    }
}

/// Creates a ring that holds `capacity_samples` samples.
pub fn audio_ring(capacity_samples: usize) -> (RingProducer, RingConsumer) {
    let (producer, consumer) = RingBuffer::new(capacity_samples.max(1));
    (
        RingProducer { inner: producer },
        RingConsumer { inner: consumer },
    )
}

#[cfg(test)]
mod tests {
    use super::audio_ring;

    #[test]
    fn push_and_pop_move_samples_in_order() {
        let (mut producer, mut consumer) = audio_ring(8);

        assert_eq!(producer.push(&[1.0, 2.0, 3.0]), 3);
        assert_eq!(consumer.available(), 3);

        let mut out = [0.0_f32; 4];
        assert_eq!(consumer.pop(&mut out), 3);
        assert_eq!(&out[..3], &[1.0, 2.0, 3.0]);
        assert_eq!(out[3], 0.0, "untouched samples must stay zero");
    }

    #[test]
    fn pushing_more_than_fits_reports_the_accepted_count() {
        let (mut producer, _consumer) = audio_ring(4);

        assert_eq!(producer.push(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), 4);
        assert_eq!(producer.available(), 0);
        assert_eq!(producer.push(&[7.0]), 0);
    }

    #[test]
    fn popping_from_an_empty_ring_returns_zero() {
        let (_producer, mut consumer) = audio_ring(4);

        let mut out = [0.0_f32; 4];
        assert_eq!(consumer.pop(&mut out), 0);
        assert_eq!(consumer.discard(), 0);
    }

    #[test]
    fn discard_drops_everything_queued() {
        let (mut producer, mut consumer) = audio_ring(1_000);
        producer.push(&[1.0; 1_000]);

        assert_eq!(consumer.discard(), 1_000);
        assert_eq!(consumer.available(), 0);
    }

    #[test]
    fn capacity_is_reported() {
        let (producer, _consumer) = audio_ring(64);
        assert!(producer.capacity() >= 64);
    }
}
