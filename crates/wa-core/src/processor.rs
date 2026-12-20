//! The audio-processing stage contract.
//!
//! A processor transforms interleaved samples in place. It runs on the decode thread —
//! never on the output callback — so it may keep state but must not allocate, block or
//! log while processing.

use crate::pcm::StreamFormat;

/// A stage that transforms audio in place.
pub trait AudioProcessor: Send {
    /// Processes interleaved samples in place.
    ///
    /// `format` describes the samples in `samples`, which always holds whole frames.
    fn process(&mut self, samples: &mut [f32], format: StreamFormat);

    /// Clears any state carried between blocks, for example filter memory.
    fn reset(&mut self);
}
