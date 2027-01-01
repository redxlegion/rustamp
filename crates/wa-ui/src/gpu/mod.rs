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

/// Which backend the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackendChoice {
    /// The GPU when a device is available, the software canvas otherwise.
    #[default]
    Auto,
    /// The GPU. The windows fall back to the software canvas when the GPU
    /// cannot be used.
    Gpu,
    /// The Vulkan backend of the GPU.
    Vulkan,
    /// The OpenGL backend of the GPU.
    Gl,
    /// The software canvas. The GPU is not touched at all.
    Software,
}

impl BackendChoice {
    /// The wgpu backends the choice allows.
    ///
    /// A choice of one backend keeps the other out of the way: a machine
    /// whose Vulkan driver cannot present and whose OpenGL driver can is
    /// then easy to tell apart from a machine where neither works.
    #[must_use]
    pub fn backends(self) -> wgpu::Backends {
        match self {
            Self::Auto | Self::Gpu => wgpu::Backends::all(),
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Gl => wgpu::Backends::GL,
            Self::Software => wgpu::Backends::empty(),
        }
    }
}

/// Chooses the backend: the one the user asked for, within what the machine
/// offers.
#[must_use]
pub fn choose_backend(choice: BackendChoice, gpu_available: bool) -> Backend {
    match choice {
        BackendChoice::Auto => {
            if gpu_available {
                Backend::Gpu
            } else {
                Backend::Software
            }
        }
        BackendChoice::Gpu | BackendChoice::Vulkan | BackendChoice::Gl => Backend::Gpu,
        BackendChoice::Software => Backend::Software,
    }
}
