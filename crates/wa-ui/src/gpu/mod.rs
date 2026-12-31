//! GPU backend for the wa-ui canvas: a wgpu-backed [`Canvas`](super::Canvas)
//! that batches draw calls into quads and packs sprites into an atlas.
//!
//! The CPU-side pieces ([`QuadBatch`], [`Atlas`]) are pure logic and are
//! covered headlessly; [`GpuCanvas`] and [`GpuContext`] require a GPU and
//! are exercised by the host at run time.

pub mod atlas;
pub mod canvas;
pub mod device;
pub mod quads;

pub use atlas::Atlas;
pub use canvas::GpuCanvas;
pub use device::{GpuContext, GpuHardware};
pub use quads::{Quad, QuadBatch};

/// Which canvas backend the host should use for a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// GPU-backed [`super::GpuCanvas`].
    Gpu,
    /// CPU [`super::SoftwareCanvas`].
    Software,
}

/// Chooses the backend: GPU when a device is available, software otherwise.
#[must_use]
pub fn choose_backend(gpu_available: bool) -> Backend {
    if gpu_available {
        Backend::Gpu
    } else {
        Backend::Software
    }
}
