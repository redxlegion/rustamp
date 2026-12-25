//! The visualisation tap: interleaved samples the engine publishes for the UI.

use rtrb::Consumer;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

/// Consumer side of the visualisation tap.
///
/// The engine publishes the processed interleaved samples after processing and
/// gain, one sample per channel per output frame. The tap is a hint for the
/// visualisation, not a data path: when nobody drains it, samples are dropped.
/// [`VisualizationTap::channels`] says how many channels each frame holds;
/// it defaults to two and the engine sets it from the output stream's format
/// when a source is opened.
pub struct VisualizationTap {
    inner: Consumer<f32>,
    channels: Arc<AtomicU16>,
}

impl VisualizationTap {
    pub(crate) fn new(inner: Consumer<f32>, channels: Arc<AtomicU16>) -> Self {
        Self { inner, channels }
    }

    /// Number of interleaved channels in each frame published to the tap.
    #[must_use]
    pub fn channels(&self) -> u16 {
        self.channels.load(Ordering::Relaxed)
    }

    /// Copies as many queued samples as fit into `out` and returns how many were copied.
    pub fn pop(&mut self, out: &mut [f32]) -> usize {
        let (popped, _remaining) = self.inner.pop_partial_slice(out);
        popped.len()
    }

    /// Returns the number of samples currently queued.
    pub fn available(&self) -> usize {
        self.inner.slots()
    }
}

impl std::fmt::Debug for VisualizationTap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VisualizationTap")
            .field("available", &self.available())
            .field("channels", &self.channels())
            .finish_non_exhaustive()
    }
}
