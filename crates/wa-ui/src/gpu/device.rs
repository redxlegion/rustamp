//! GPU device acquisition.
//!
//! The instance is created once, at startup, with the display handle of
//! the event loop, so that the GPU can create a surface for a window. The
//! adapter and the device follow later: they are chosen for the surface
//! of the window that presents, because an adapter is only of use when it
//! can present to that surface, and wgpu can only judge that once the
//! surface exists.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

use crate::error::UiError;

/// The adapter, device and queue the windows present through.
#[derive(Debug, Clone)]
pub struct GpuHardware {
    /// The adapter the device was created from, and the one the surfaces
    /// are configured against.
    pub adapter: wgpu::Adapter,
    /// The logical device.
    pub device: Arc<wgpu::Device>,
    /// The default command queue.
    pub queue: Arc<wgpu::Queue>,
}

/// A shared wgpu instance, and the hardware acquired for it.
#[derive(Debug, Clone)]
pub struct GpuContext {
    /// The wgpu instance.
    pub instance: Arc<wgpu::Instance>,
    /// The hardware, acquired for the first surface that presents.
    hardware: Arc<Mutex<Option<GpuHardware>>>,
    /// Whether the GPU reported an error the windows cannot recover from.
    failed: Arc<AtomicBool>,
    /// The backends the adapter is looked for in.
    backends: wgpu::Backends,
}

impl GpuContext {
    /// Attempts to acquire the shared GPU context, returning `None` when
    /// no adapter is available.
    ///
    /// The display handle names the display the windows live on; the GPU
    /// needs it to create the surface of a window. The first attempt
    /// decides for the rest of the process.
    pub fn try_acquire(display: OwnedDisplayHandle, backends: wgpu::Backends) -> Option<Self> {
        static CONTEXT: OnceLock<Option<GpuContext>> = OnceLock::new();
        CONTEXT
            .get_or_init(|| acquire_within(display, backends))
            .clone()
    }

    /// The hardware that presents `surface`, acquired once and shared.
    ///
    /// The adapter is requested for the surface, so that wgpu only offers
    /// the adapters that can present to it, and the device is created from
    /// that same adapter: a surface is validated against the adapter of
    /// its device, so the two have to be one and the same.
    ///
    /// The hardware is kept for every window. A window the adapter cannot
    /// present to is an error, not a reason to switch adapters halfway
    /// through the run.
    pub fn hardware(&self, surface: &wgpu::Surface<'_>) -> Result<GpuHardware, UiError> {
        let mut slot = self
            .hardware
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(hardware) = slot.as_ref() {
            return Ok(hardware.clone());
        }
        let hardware = acquire_hardware(&self.instance, surface, &self.failed, self.backends)?;
        *slot = Some(hardware.clone());
        Ok(hardware)
    }

    /// Whether the GPU reported an error the windows cannot recover from.
    ///
    /// A GPU failure is permanent: the windows fall back to the software
    /// canvas and stay there.
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// Creates the surface a window presents to.
    ///
    /// The surface is created on the calling thread, which has to be the
    /// main thread: some platforms only hand out the window handle there.
    /// The surface keeps the window alive, so it outlives the call.
    pub fn surface(&self, window: &Arc<Window>) -> Result<wgpu::Surface<'static>, UiError> {
        self.instance
            .create_surface(wgpu::SurfaceTarget::from_window_without_display(
                Arc::clone(window),
            ))
            .map_err(|error| UiError::Host(format!("cannot create GPU surface: {error}")))
    }
}

/// How long the driver may take to name an adapter.
///
/// The driver is asked for an adapter while the instance is created, and it
/// can block in that call. The main thread waits no longer than this, and
/// then does without a GPU.
const ACQUIRE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Creates the context, giving the driver a limit.
///
/// The instance is created on a worker thread, and the main thread waits no
/// longer than [`ACQUIRE_TIMEOUT`]. A driver that blocks while it is asked
/// for an adapter must not keep the windows from appearing.
fn acquire_within(display: OwnedDisplayHandle, backends: wgpu::Backends) -> Option<GpuContext> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new()
        .name("rustamp-gpu-init".to_owned())
        .spawn(move || {
            let _ = sender.send(acquire(display, backends));
        });
    if started.is_err() {
        tracing::warn!("cannot start the GPU thread");
        return None;
    }
    match receiver.recv_timeout(ACQUIRE_TIMEOUT) {
        Ok(context) => context,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            tracing::warn!(
                "the GPU did not answer within {} s",
                ACQUIRE_TIMEOUT.as_secs()
            );
            None
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            tracing::warn!("the GPU thread ended");
            None
        }
    }
}

/// Creates the instance and checks that the machine has a GPU at all.
///
/// Which adapter the windows use is decided later, for the surface of the
/// window that presents: only then can an adapter be judged on whether it
/// can present to it.
fn acquire(display: OwnedDisplayHandle, backends: wgpu::Backends) -> Option<GpuContext> {
    let mut descriptor = instance_descriptor(Box::new(display));
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .ok()?;
    let info = adapter.get_info();
    tracing::info!(
        adapter = %info.name,
        backend = ?info.backend,
        device_type = ?info.device_type,
        driver = %info.driver,
        "the GPU is available"
    );
    Some(GpuContext {
        instance: Arc::new(instance),
        hardware: Arc::new(Mutex::new(None)),
        failed: Arc::new(AtomicBool::new(false)),
        backends,
    })
}

/// Requests the adapter that can present to `surface` and makes a device
/// from it.
///
/// The adapters are enumerated on their own and each one is asked about the
/// surface separately. A request that names the surface asks the driver
/// about every adapter in one go, and a driver that cannot present to the
/// window can block in that call: the application then waits for a frame
/// that never comes, and no window appears.
///
/// A GPU error that no window can see must not take the process down: the
/// windows fall back to the software canvas instead.
fn acquire_hardware(
    instance: &wgpu::Instance,
    surface: &wgpu::Surface<'_>,
    failed: &Arc<AtomicBool>,
    backends: wgpu::Backends,
) -> Result<GpuHardware, UiError> {
    // The backends are tried in order: Vulkan first, then OpenGL. The two
    // drivers behave differently on the same machine — a Vulkan driver
    // that cannot present to a window on Wayland while the OpenGL driver
    // can — so the order decides which one the windows use.
    for backend in [wgpu::Backends::VULKAN, wgpu::Backends::GL] {
        if !backends.contains(backend) {
            continue;
        }
        let adapters = pollster::block_on(instance.enumerate_adapters(backend));
        let mut chosen: Option<(wgpu::Adapter, u8)> = None;
        for adapter in adapters {
            let info = adapter.get_info();
            // The capabilities are empty when the adapter cannot present to
            // the surface: the driver said no, or said nothing at all.
            let capabilities = surface.get_capabilities(&adapter);
            let presentable = !capabilities.formats.is_empty();
            tracing::info!(
                adapter = %info.name,
                backend = ?info.backend,
                device_type = ?info.device_type,
                driver = %info.driver,
                presentable,
                "GPU adapter"
            );
            if !presentable {
                continue;
            }
            // A software rasterizer is the last resort, but it is a real
            // path: it draws the windows on the CPU through the driver,
            // with the shaders the software canvas does not have.
            if info.device_type == wgpu::DeviceType::Cpu {
                tracing::info!(
                    adapter = %info.name,
                    "the adapter is a software rasterizer"
                );
            }
            // A discrete GPU presents better than an integrated one, and a
            // software rasterizer is the last of all.
            let rank = match info.device_type {
                wgpu::DeviceType::DiscreteGpu => 0,
                wgpu::DeviceType::IntegratedGpu => 1,
                _ => 2,
            };
            if chosen.as_ref().is_none_or(|(_, best)| rank < *best) {
                chosen = Some((adapter, rank));
            }
        }
        if let Some((adapter, _)) = chosen {
            return make_hardware(adapter, failed);
        }
    }
    Err(UiError::Host(
        "no GPU adapter can present to this window".to_owned(),
    ))
}

/// Makes the device and the queue for `adapter`.
fn make_hardware(adapter: wgpu::Adapter, failed: &Arc<AtomicBool>) -> Result<GpuHardware, UiError> {
    let chosen_info = adapter.get_info();
    tracing::info!(
        adapter = %chosen_info.name,
        backend = ?chosen_info.backend,
        device_type = ?chosen_info.device_type,
        "the windows present through this adapter"
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: None,
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        default_queue: wgpu::QueueDescriptor { label: None },
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|error| UiError::Host(format!("cannot create a GPU device: {error}")))?;
    let failed = Arc::clone(failed);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        failed.store(true, Ordering::Relaxed);
        tracing::error!("GPU error: {error}");
    }));
    Ok(GpuHardware {
        adapter,
        device: Arc::new(device),
        queue: Arc::new(queue),
    })
}

/// The wgpu instance descriptor, carrying the display the windows live on.
///
/// The GPU needs the display to create the surface of a window.
fn instance_descriptor(
    display: Box<dyn wgpu::wgt::WgpuHasDisplayHandle>,
) -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor::new_with_display_handle(display)
}

/// The display handle has to cross the thread boundary that creates the
/// surface.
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
