//! GPU device acquisition.
//!
//! [`GpuContext::try_acquire`] creates a single shared wgpu instance,
//! device, and queue. Acquisition is attempted once (cached in a
//! `OnceLock`); any failure yields `None` so the host can fall back to the
//! software canvas.

use std::sync::{Arc, OnceLock};

use winit::event_loop::OwnedDisplayHandle;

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
    ///
    /// The display handle names the display the windows live on. The GPU
    /// needs it to create the surface of a window.
    pub fn try_acquire(display: OwnedDisplayHandle) -> Option<Self> {
        static CONTEXT: OnceLock<Option<GpuContext>> = OnceLock::new();
        CONTEXT.get_or_init(|| acquire(display)).clone()
    }
}

fn acquire(display: OwnedDisplayHandle) -> Option<GpuContext> {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(instance_descriptor(Box::new(display)));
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

/// The instance descriptor, with the display the windows live on.
///
/// A surface belongs to the display of its window, and the instance is what
/// tells the GPU which display that is. Without it the GPU cannot create a
/// surface for a window at all.
fn instance_descriptor(
    display: Box<dyn wgpu::wgt::WgpuHasDisplayHandle>,
) -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor::new_with_display_handle(display)
}

/// The display handle outlives the instance, so it has to be shareable.
///
/// The instance keeps the handle for as long as it lives, and the GPU
/// context is shared between the windows.
const _: fn() = || {
    fn shareable<T: Send + Sync + 'static>() {}
    shareable::<OwnedDisplayHandle>();
};

#[cfg(test)]
mod tests {
    use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle};

    use super::instance_descriptor;

    /// A display that is not there.
    ///
    /// The instance only reads the handle when it creates a surface, and
    /// that needs a real display, so the test never gets that far.
    #[derive(Debug)]
    struct NoDisplay;

    impl HasDisplayHandle for NoDisplay {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Err(HandleError::NotSupported)
        }
    }

    #[test]
    fn the_instance_carries_the_display_handle() {
        let descriptor = instance_descriptor(Box::new(NoDisplay));
        assert!(
            descriptor.display.is_some(),
            "the instance must know the display, or it cannot create a surface"
        );
    }
}
