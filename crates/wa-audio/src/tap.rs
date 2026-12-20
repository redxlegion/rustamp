//! The visualisation tap: mono samples the engine publishes for the UI.

use rtrb::Consumer;

/// Consumer side of the visualisation tap.
///
/// The engine publishes one mono sample per output frame after processing and gain. The
/// tap is a hint for the visualisation, not a data path: when nobody drains it, samples
/// are dropped.
pub struct VisualizationTap {
    inner: Consumer<f32>,
}

impl VisualizationTap {
    pub(crate) fn new(inner: Consumer<f32>) -> Self {
        Self { inner }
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
            .finish_non_exhaustive()
    }
}
