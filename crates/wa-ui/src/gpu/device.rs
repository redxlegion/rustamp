//! GPU device acquisition.
//!
//! [`GpuContext::try_acquire`] creates a single shared wgpu instance,
//! device, and queue. Acquisition is attempted once (cached in a
//! `OnceLock`); any failure yields `None` so the host can fall back to the
//! software canvas.

use std::sync::{Arc, LazyLock};

/// A shared wgpu instance, device, and queue.
#[derive(Debug, Clone)]
pub struct GpuContext {
    /// The wgpu instance.
    pub instance: Arc<wgpu::Instance>,
    /// The logical device.
    pub device: Arc<wgpu::Device>,
    /// The default command queue.
    pub queue: Arc<wgpu::Queue>,
}

impl GpuContext {
    /// Attempts to acquire the shared GPU context, returning `None` when
    /// no adapter is available. The result is cached: a failed attempt is
    /// not retried.
    pub fn try_acquire() -> Option<Self> {
        static CONTEXT: LazyLock<Option<GpuContext>> = LazyLock::new(acquire);
        CONTEXT.clone()
    }
}

fn acquire() -> Option<GpuContext> {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .ok()?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: None,
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                default_queue: wgpu::QueueDescriptor { label: None },
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()?;
        Some(GpuContext {
            instance: Arc::new(instance),
            device: Arc::new(device),
            queue: Arc::new(queue),
        })
    })
}
