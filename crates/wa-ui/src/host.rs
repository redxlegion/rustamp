//! Winit hosting: windows, snapping, shading and input.
//!
//! The pure geometry decisions — the docked layout, the edge snap and the shaded height —
//! are free functions with no window handle, so they are tested without a display. The
//! winit host only arranges the windows and forwards events to the retained model.
//!
//! The one unsafe boundary in this module is the pair of raw-handle interop impls at the
//! top of the file. Each is justified in its own doc comment; everything else is safe.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WindowHandle,
};
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId, WindowLevel};

use std::path::PathBuf;

use crate::active::ActiveSkin;
use crate::app::{SkinLoadEvent, UiApp};
use crate::canvas::Rect;
use crate::error::UiError;
use crate::gpu::{Backend, GpuCanvas, GpuContext, choose_backend};
use crate::model::{HitTarget, UiAction};
// The window vocabulary lives in the model, but the host has always owned it.
pub use crate::model::WindowKind;
use crate::skin::Skin;
use crate::software::SoftwareCanvas;
use crate::strings::{StringId, current, current_format};
use crate::widgets::round_to_i32;
use crate::windows::{
    EQ_WINDOW_SIZE, MAIN_WINDOW_SIZE, PLAYLIST_WINDOW_SIZE, VIS_WINDOW_SIZE, render_equalizer,
    render_main, render_playlist, render_visualization,
};

/// A display handle that outlives the borrow.
///
/// The softbuffer context needs a `HasDisplayHandle` implementation. The handle is the raw
/// display handle of the live `EventLoop`; it is only ever used while the event loop is
/// running, which is exactly how long the `Host` lives.
#[derive(Clone, Copy)]
struct OwnedDisplayHandle(RawDisplayHandle);

impl HasDisplayHandle for OwnedDisplayHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: the stored handle is the raw display handle of the live event loop, and
        // the handle outlives the context because the `Host` owns the event loop.
        Ok(unsafe { DisplayHandle::borrow_raw(self.0) })
    }
}

/// A window handle that outlives the borrow.
///
/// Same reasoning as [`RawDisplayHandle`]: the stored handle is the raw window handle of a
/// `Window` owned by the `Host`, so it is valid for the lifetime of the surface.
#[derive(Clone, Copy)]
struct OwnedWindowHandle(RawWindowHandle);

impl HasWindowHandle for OwnedWindowHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the stored handle is the raw window handle of the live window, and the
        // window outlives the surface because the `Host` owns both.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

/// The display's scale factor, rounded to a whole number.
///
/// The skin is drawn at an integer scale, so a fractional display factor
/// is rounded to the nearest whole number of skin pixels: a factor of
/// `1.25` renders at `1` and `1.5` at `2`. A factor below `1` renders
/// at `1`.
// The rounding is the point of the function: the display factor is
// converted to a whole number of skin pixels, clamped at `1`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
#[must_use]
fn display_scale_for(factor: f64) -> u32 {
    (factor.round() as u32).max(1)
}

/// Returns `1` for a positive value, `-1` for a negative value and `0` otherwise.
fn signum<T: PartialOrd + Default + Copy>(value: T) -> i32 {
    if value > T::default() {
        1
    } else if value < T::default() {
        -1
    } else {
        0
    }
}

impl WindowKind {
    /// The window's title.
    fn title(self) -> &'static str {
        match self {
            Self::Main => current(StringId::WindowTitleMain),
            Self::Equalizer => current(StringId::WindowTitleEqualizer),
            Self::Playlist => current(StringId::WindowTitlePlaylist),
            Self::Visualization => current(StringId::WindowTitleVisualization),
        }
    }

    /// The window's logical size.
    fn logical_size(self) -> (u32, u32) {
        match self {
            Self::Main => MAIN_WINDOW_SIZE,
            Self::Equalizer => EQ_WINDOW_SIZE,
            Self::Playlist => PLAYLIST_WINDOW_SIZE,
            Self::Visualization => VIS_WINDOW_SIZE,
        }
    }
}

/// The four docked windows, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowLayout {
    /// Main player window.
    pub main: Rect,
    /// Equalizer window.
    pub eq: Rect,
    /// Playlist window.
    pub playlist: Rect,
    /// Visualisation window.
    pub vis: Rect,
}

/// Returns the four windows stacked vertically at `origin`.
///
/// `scale` multiplies every offset and size, so the dock scales uniformly.
#[must_use]
pub fn docked_layout(origin: (i32, i32), scale: u32) -> WindowLayout {
    let scale = scale.max(1);
    let logical = |(width, height): (u32, u32)| {
        (
            i32::try_from(width.saturating_mul(scale)).unwrap_or(0),
            i32::try_from(height.saturating_mul(scale)).unwrap_or(0),
        )
    };

    let (main_w, main_h) = logical(MAIN_WINDOW_SIZE);
    let (eq_w, eq_h) = logical(EQ_WINDOW_SIZE);
    let (playlist_w, playlist_h) = logical(PLAYLIST_WINDOW_SIZE);
    let (vis_w, vis_h) = logical(VIS_WINDOW_SIZE);

    let main = Rect::new(origin.0, origin.1, main_w, main_h);
    let eq = Rect::new(origin.0, main.bottom(), eq_w, eq_h);
    let playlist = Rect::new(origin.0, eq.bottom(), playlist_w, playlist_h);
    let vis = Rect::new(origin.0, playlist.bottom(), vis_w, vis_h);

    WindowLayout {
        main,
        eq,
        playlist,
        vis,
    }
}

/// Snaps the moving window to a nearby window edge, if any is within `threshold` pixels.
///
/// Returns the snapped position `(x, y)`. Only the axis of the closest candidate edge is
/// adjusted; the other axis is left unchanged. Returns the input unchanged when nothing
/// is within the threshold.
#[must_use]
pub fn snap_position(moving: Rect, others: &[Rect], threshold: i32) -> (i32, i32) {
    if threshold <= 0 {
        return (moving.x, moving.y);
    }

    // (distance, is_x_axis, snapped_value)
    let mut best: Option<(i32, bool, i32)> = None;

    let consider = |distance: i32, is_x: bool, value: i32, best: &mut Option<(i32, bool, i32)>| {
        if !(1..=threshold).contains(&distance) {
            return;
        }
        if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
            *best = Some((distance, is_x, value));
        }
    };

    for other in others {
        // Moving's left edge near the other's right edge: snap flush on the right side.
        consider(moving.x - other.right(), true, other.right(), &mut best);
        // Moving's right edge near the other's left edge: snap flush on the left side.
        consider(
            other.x - moving.right(),
            true,
            other.x - moving.width,
            &mut best,
        );
        // Moving's top edge near the other's bottom edge: snap flush on the bottom.
        consider(moving.y - other.bottom(), false, other.bottom(), &mut best);
        // Moving's bottom edge near the other's top edge: snap flush on the top.
        consider(
            other.y - moving.bottom(),
            false,
            other.y - moving.height,
            &mut best,
        );
    }

    match best {
        Some((_, true, x)) => (x, moving.y),
        Some((_, false, y)) => (moving.x, y),
        None => (moving.x, moving.y),
    }
}

/// Height of a shaded window: just its title bar.
#[must_use]
pub fn shade_height(_window: WindowKind) -> u32 {
    u32::try_from(Skin::builtin().title_bar_height).unwrap_or(14)
}

/// Whether the platform has a "Reduce motion" setting.
///
/// Only macOS has one; the other platforms never reduce motion.
const PLATFORM_HAS_REDUCE_MOTION: bool = cfg!(target_os = "macos");

/// Whether the system asks for reduced motion.
///
/// On macOS this reads the "Reduce motion" accessibility setting; on the other
/// platforms the setting does not exist and motion is never reduced. The
/// setting is read once at startup, so changing it needs a restart.
#[must_use]
pub fn reduced_motion() -> bool {
    platform_reduced_motion()
}

/// The platform's "Reduce motion" setting.
///
/// The query is the only platform-specific part: the binding is a macOS-only
/// dependency and cannot be compiled elsewhere. The rule that turns the query
/// into the application's answer is ordinary code, so the fallback is compiled
/// and asserted on every platform.
fn platform_reduced_motion() -> bool {
    reduce_motion(PLATFORM_HAS_REDUCE_MOTION, query_reduce_motion())
}

/// Whether the application reduces motion.
///
/// Motion is reduced only where the platform has the setting and the setting
/// asks for it; a platform without the setting never reduces motion.
fn reduce_motion(has_setting: bool, setting: bool) -> bool {
    has_setting && setting
}

/// The macOS "Reduce motion" setting.
#[cfg(target_os = "macos")]
fn query_reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// The value of the setting on the platforms that have none.
#[cfg(not(target_os = "macos"))]
fn query_reduce_motion() -> bool {
    reduce_motion(false, false)
}

/// The action a focus key press produces.
///
/// `Tab` moves the focus to the next widget, `Shift+Tab` to the previous one
/// and `Enter` activates the focused widget. Every other key is not a focus
/// key, and a key pressed with Ctrl, Alt or Super is not a focus key either:
/// those combinations belong to the application and the window manager.
#[must_use]
pub fn focus_key_action(key: &Key, modifiers: ModifiersState) -> Option<UiAction> {
    if modifiers.control_key() || modifiers.alt_key() || modifiers.super_key() {
        return None;
    }
    match key {
        Key::Named(NamedKey::Tab) if modifiers.shift_key() => Some(UiAction::FocusPrevious),
        Key::Named(NamedKey::Tab) => Some(UiAction::FocusNext),
        Key::Named(NamedKey::Enter) => Some(UiAction::ActivateFocus),
        _ => None,
    }
}

/// Where the initial skin comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkinSource {
    /// The embedded default skin.
    Embedded,
    /// A skin file on disk.
    Path(PathBuf),
}

/// Options for [`run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOptions {
    /// Integer scale factor applied to every window.
    pub scale: u32,
    /// Whether the windows stay above other applications.
    pub always_on_top: bool,
    /// The skin to load at startup, if any.
    pub skin: Option<SkinSource>,
    /// Directory scanned for skins when cycling with Ctrl+Shift+S.
    pub skins_dir: Option<PathBuf>,
}

impl Default for HostOptions {
    fn default() -> Self {
        Self {
            scale: 1,
            always_on_top: false,
            skin: None,
            skins_dir: None,
        }
    }
}

/// Lists the skin files (`.wsz`, `.wal`, `.zip`) in `dir`, sorted by path.
/// A missing or unreadable directory yields an empty list.
#[must_use]
pub fn skins_in_dir(dir: &std::path::Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("wsz")
                    || ext.eq_ignore_ascii_case("wal")
                    || ext.eq_ignore_ascii_case("zip")
            })
        })
        .collect();
    paths.sort();
    paths
}

/// Runs the host: creates the windows, pumps events and renders the retained model.
///
/// Returns when the main window is closed or the event loop exits.
///
/// # Errors
///
/// Returns an error when the event loop or any window cannot be created, or when
/// rendering a surface fails fatally.
pub fn run(app: UiApp, options: HostOptions) -> Result<(), UiError> {
    let event_loop = EventLoop::new().map_err(|err| UiError::Host(err.to_string()))?;
    let initial_skin = options.skin.clone();
    let mut host = Host::new(app, options);
    if let Some(context) = GpuContext::try_acquire() {
        host.backend = choose_backend(true);
        host.gpu_context = Some(context);
    }
    if let Some(SkinSource::Path(path)) = &initial_skin {
        match wa_skin::load_file(path) {
            Ok(skin) => {
                host.app.set_active_skin(ActiveSkin::from_skin(skin));
                host.current_skin_path = Some(path.clone());
            }
            Err(err) => {
                let path = path.display().to_string();
                let error = err.to_string();
                eprintln!(
                    "{}",
                    current_format(
                        StringId::ErrorSkinLoad,
                        &[("path", path.as_str()), ("error", error.as_str())]
                    )
                );
            }
        }
    }
    event_loop
        .run_app(&mut host)
        .map_err(|err| UiError::Host(err.to_string()))?;
    Ok(())
}

/// Per-window state owned by the host.
struct WindowState {
    kind: WindowKind,
    window: Window,
    surface: Surface<OwnedDisplayHandle, OwnedWindowHandle>,
    shaded: bool,
}

struct Host {
    app: UiApp,
    options: HostOptions,
    /// The display's scale factor, rounded to a whole number, as set when
    /// the windows are created. `1` until then.
    display_scale: u32,
    windows: Vec<WindowState>,
    drag: Option<(WindowId, HitTarget)>,
    last_title_click: Option<(WindowId, Instant)>,
    last_row_click: Option<(WindowId, usize, Instant)>,
    hidden: std::collections::HashSet<WindowId>,
    cursor: HashMap<WindowId, (f32, f32)>,
    last_tick: Option<Instant>,
    /// The last modifier state the window manager reported.
    modifiers: ModifiersState,
    gpu_context: Option<GpuContext>,
    backend: Backend,
    current_skin_path: Option<PathBuf>,
}

impl Host {
    fn new(app: UiApp, options: HostOptions) -> Self {
        Self {
            app,
            options,
            display_scale: 1,
            windows: Vec::new(),
            drag: None,
            last_title_click: None,
            last_row_click: None,
            hidden: std::collections::HashSet::new(),
            cursor: HashMap::new(),
            last_tick: None,
            modifiers: ModifiersState::empty(),
            gpu_context: None,
            backend: Backend::Software,
            current_skin_path: None,
        }
    }

    /// The user's zoom, from the configuration or the `--scale` flag.
    fn user_scale(&self) -> u32 {
        self.options.scale.max(1)
    }

    /// The total zoom: the user's scale times the display's scale factor,
    /// so the skin is drawn large enough to fill a physical-pixel buffer.
    fn logical_scale(&self) -> u32 {
        self.user_scale() * self.display_scale
    }

    fn create_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<(), UiError> {
        if !self.windows.is_empty() {
            return Ok(());
        }

        // The layout is in user-scale logical pixels. The display's scale
        // factor is only known once a window exists, so the windows are
        // created at that size and corrected to physical pixels below.
        let layout = docked_layout((0, 0), self.user_scale());
        let rects = [
            (WindowKind::Main, layout.main),
            (WindowKind::Equalizer, layout.eq),
            (WindowKind::Playlist, layout.playlist),
            (WindowKind::Visualization, layout.vis),
        ];

        let mut windows: Vec<(WindowKind, Rect, Window)> = Vec::new();
        for (kind, rect) in rects {
            let attributes = Window::default_attributes()
                .with_title(kind.title())
                .with_inner_size(winit::dpi::PhysicalSize::new(
                    u32::try_from(rect.width.max(1)).unwrap_or(1),
                    u32::try_from(rect.height.max(1)).unwrap_or(1),
                ))
                .with_position(winit::dpi::PhysicalPosition::new(rect.x, rect.y))
                .with_resizable(false)
                .with_decorations(false)
                .with_window_level(if self.options.always_on_top {
                    WindowLevel::AlwaysOnTop
                } else {
                    WindowLevel::Normal
                });

            let window = event_loop.create_window(attributes).map_err(|err| {
                let error = err.to_string();
                UiError::Host(current_format(
                    StringId::ErrorWindowCreate,
                    &[("window", kind.title()), ("error", error.as_str())],
                ))
            })?;
            windows.push((kind, rect, window));
        }

        // The display's scale factor turns logical sizes into the physical
        // pixels the window actually needs; without it a HiDPI display
        // shows every window at a fraction of its intended size.
        self.display_scale = display_scale_for(windows[0].2.scale_factor());
        for (_, rect, window) in &windows {
            let physical = self.display_scale;
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(
                u32::try_from(rect.width.max(1)).unwrap_or(1) * physical,
                u32::try_from(rect.height.max(1)).unwrap_or(1) * physical,
            ));
            window.set_outer_position(winit::dpi::PhysicalPosition::new(
                rect.x * i32::try_from(physical).unwrap_or(1),
                rect.y * i32::try_from(physical).unwrap_or(1),
            ));
        }

        let display_handle = OwnedDisplayHandle(
            windows[0]
                .2
                .display_handle()
                .map_err(|err| UiError::Host(format!("cannot read display handle: {err}")))?
                .as_raw(),
        );
        let context = Context::new(display_handle)
            .map_err(|err| UiError::Host(format!("cannot create softbuffer context: {err}")))?;

        let mut states = Vec::new();
        for (kind, _rect, window) in windows {
            let window_handle = OwnedWindowHandle(
                window
                    .window_handle()
                    .map_err(|err| UiError::Host(format!("cannot read window handle: {err}")))?
                    .as_raw(),
            );
            let mut surface = Surface::new(&context, window_handle)
                .map_err(|err| UiError::Host(format!("cannot create surface: {err}")))?;

            let size = window.inner_size();
            if let (Some(width), Some(height)) =
                (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
            {
                surface
                    .resize(width, height)
                    .map_err(|err| UiError::Host(format!("cannot resize surface: {err}")))?;
            }

            states.push(WindowState {
                kind,
                window,
                surface,
                shaded: false,
            });
        }

        self.windows = states;
        Ok(())
    }

    fn draw_window(&mut self, window_id: WindowId) {
        let Some(index) = self
            .windows
            .iter()
            .position(|state| state.window.id() == window_id)
        else {
            return;
        };

        let kind = self.windows[index].kind;
        let scale = self.logical_scale();
        let size = self.windows[index].window.inner_size();
        let Some(width) = NonZeroU32::new(size.width) else {
            return;
        };
        let Some(height) = NonZeroU32::new(size.height) else {
            return;
        };

        let skin = self.app.active_skin();
        if self.backend == Backend::Gpu
            && self.draw_window_gpu(window_id, kind, scale, width, height)
        {
            return;
        }
        if self.backend == Backend::Gpu {
            self.backend = Backend::Software;
            eprintln!("rustamp: GPU rendering failed; falling back to software");
        }

        let mut canvas = SoftwareCanvas::new(width.get(), height.get());
        let model = self.app.model();
        match kind {
            WindowKind::Main => render_main(&mut canvas, model, &skin, scale, true, false),
            WindowKind::Equalizer => render_equalizer(&mut canvas, model, &skin, scale),
            WindowKind::Playlist => render_playlist(&mut canvas, model, &skin, scale),
            WindowKind::Visualization => {
                let vis = self.app.render_vis_plugin(&model.spectrum);
                render_visualization(&mut canvas, model, &skin, scale, vis.as_ref());
            }
        }

        let surface = &mut self.windows[index].surface;
        if surface.resize(width, height).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };

        // softbuffer presents u32 pixels in 0xAABBGGRR order (R in the low byte).
        for (slot, chunk) in buffer.iter_mut().zip(canvas.pixels().as_chunks::<4>().0) {
            let (r, g, b, a) = (chunk[0], chunk[1], chunk[2], chunk[3]);
            *slot =
                (u32::from(a) << 24) | (u32::from(b) << 16) | (u32::from(g) << 8) | u32::from(r);
        }

        let _ = buffer.present();
    }

    /// Renders `window_id` through a [`GpuCanvas`] for this frame. Returns
    /// `false` when the GPU path cannot be used, so the caller falls back
    /// to the software canvas.
    fn draw_window_gpu(
        &mut self,
        window_id: WindowId,
        kind: WindowKind,
        scale: u32,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> bool {
        let Some(context) = &self.gpu_context else {
            return false;
        };
        let Some(state) = self
            .windows
            .iter_mut()
            .find(|state| state.window.id() == window_id)
        else {
            return false;
        };
        let mut canvas = match GpuCanvas::new(&state.window, context, (width.get(), height.get())) {
            Ok(canvas) => canvas,
            Err(err) => {
                eprintln!("rustamp: cannot create GPU canvas: {err}");
                return false;
            }
        };
        let model = self.app.model();
        let skin = self.app.active_skin();
        match kind {
            WindowKind::Main => render_main(&mut canvas, model, &skin, scale, true, false),
            WindowKind::Equalizer => render_equalizer(&mut canvas, model, &skin, scale),
            WindowKind::Playlist => render_playlist(&mut canvas, model, &skin, scale),
            WindowKind::Visualization => {
                let vis = self.app.render_vis_plugin(&model.spectrum);
                render_visualization(&mut canvas, model, &skin, scale, vis.as_ref());
            }
        }
        canvas.render().is_ok()
    }

    /// Requests the next skin in the configured skins directory.
    fn cycle_skins(&mut self) {
        let Some(dir) = &self.options.skins_dir else {
            return;
        };
        let paths = skins_in_dir(dir);
        if paths.is_empty() {
            return;
        }
        let next = match &self.current_skin_path {
            Some(current) => paths.iter().position(|path| path == current).map_or_else(
                || paths[0].clone(),
                |index| paths[(index + 1) % paths.len()].clone(),
            ),
            None => paths[0].clone(),
        };
        self.app.request_skin_load(next);
    }

    // Cursor positions are device pixels; narrowing f64 to f32 is exact for any
    // pointer position a window can have.
    #[allow(clippy::cast_possible_truncation)]
    fn logical_position(
        &self,
        window_id: WindowId,
        physical: winit::dpi::PhysicalPosition<f64>,
    ) -> (f32, f32) {
        let Some(window) = self
            .windows
            .iter()
            .find(|state| state.window.id() == window_id)
        else {
            return (0.0, 0.0);
        };
        // The rounded factor matches the integer scale the skin is drawn
        // at; dividing by the raw factor would leave hit tests off by the
        // rounding on fractional displays.
        let factor = f64::from(display_scale_for(window.window.scale_factor()));
        let scale = self.user_scale() as f32;
        (
            (physical.x / factor) as f32 / scale,
            (physical.y / factor) as f32 / scale,
        )
    }

    fn hit_test(&self, window_id: WindowId, position: (f32, f32)) -> Option<HitTarget> {
        let state = self
            .windows
            .iter()
            .find(|state| state.window.id() == window_id)?;
        let (x, y) = (round_to_i32(position.0), round_to_i32(position.1));
        let skin = Skin::builtin();
        match state.kind {
            WindowKind::Main => crate::windows::main_hit_test(x, y, skin),
            WindowKind::Equalizer => crate::windows::equalizer_hit_test(x, y, skin),
            WindowKind::Playlist => crate::windows::playlist_hit_test(x, y, self.app.model(), skin),
            WindowKind::Visualization => crate::windows::visualization_hit_test(x, y, skin),
        }
    }

    fn action_for_target(
        &mut self,
        window_id: WindowId,
        target: HitTarget,
        position: (f32, f32),
    ) -> Option<UiAction> {
        let state = self
            .windows
            .iter()
            .find(|state| state.window.id() == window_id)?;
        let (x, y) = (round_to_i32(position.0), round_to_i32(position.1));
        let skin = Skin::builtin();
        match state.kind {
            WindowKind::Main => crate::windows::main_action(target, x, skin),
            WindowKind::Equalizer => crate::windows::equalizer_action(target, x, y, skin),
            WindowKind::Playlist => crate::windows::playlist_action(target, x, y, skin),
            WindowKind::Visualization => crate::windows::visualization_action(target, x, y, skin),
        }
    }

    fn handle_mouse_input(
        &mut self,
        window_id: WindowId,
        button: MouseButton,
        state: ElementState,
    ) {
        if state == ElementState::Released {
            if self.drag.is_some_and(|(id, _)| id == window_id) {
                self.drag = None;
            }
            return;
        }
        if button != MouseButton::Left {
            return;
        }

        let Some(position) = self.cursor.get(&window_id).copied() else {
            return;
        };

        let Some(target) = self.hit_test(window_id, position) else {
            self.drag = None;
            return;
        };

        if matches!(target, HitTarget::TitleBar) {
            let now = Instant::now();
            if let Some((id, when)) = self.last_title_click
                && id == window_id
                && now.duration_since(when) < Duration::from_millis(400)
            {
                self.toggle_shade(window_id);
                self.last_title_click = None;
                return;
            }
            self.last_title_click = Some((window_id, now));
            // The windows have no decorations, so the window manager never
            // starts a drag; the title bar is the only handle.
            if let Some(state) = self
                .windows
                .iter()
                .find(|state| state.window.id() == window_id)
            {
                let _ = state.window.drag_window();
            }
            return;
        }

        // The EQ and playlist toggles hide or show their window.
        if matches!(target, HitTarget::EqualizerToggle) {
            self.toggle_window_visible(WindowKind::Equalizer);
            return;
        }
        if matches!(target, HitTarget::PlaylistToggle) {
            self.toggle_window_visible(WindowKind::Playlist);
            return;
        }

        // A playlist row selects on the first click and plays on the second.
        if let HitTarget::PlaylistRow(index) = target {
            let now = Instant::now();
            if let Some((id, row, when)) = self.last_row_click
                && id == window_id
                && row == index
                && now.duration_since(when) < Duration::from_millis(400)
            {
                self.last_row_click = None;
                let _ = self.app.handle_action(UiAction::PlayIndex(index));
                return;
            }
            self.last_row_click = Some((window_id, index, now));
            let _ = self.app.handle_action(UiAction::SelectIndex(index));
            return;
        }

        // Sliders and bars drag continuously; other targets fire once per click.
        let draggable = matches!(
            target,
            HitTarget::PositionBar
                | HitTarget::VolumeSlider
                | HitTarget::PanSlider
                | HitTarget::EqPreamp
                | HitTarget::EqBand(_)
        );

        if draggable {
            self.drag = Some((window_id, target));
        }

        if let Some(action) = self.action_for_target(window_id, target, position) {
            match action {
                UiAction::OpenFiles => self.open_files_dialog(),
                action => {
                    let _ = self.app.handle_action(action);
                }
            }
        }
    }

    /// Opens the platform file dialog and adds the chosen files to the playlist.
    fn open_files_dialog(&mut self) {
        let Some(paths) = rfd::FileDialog::new().pick_files() else {
            return;
        };
        if !paths.is_empty() {
            let _ = self.app.handle_action(UiAction::AddPaths(paths));
        }
    }

    fn handle_cursor_moved(
        &mut self,
        window_id: WindowId,
        position: winit::dpi::PhysicalPosition<f64>,
    ) {
        self.cursor
            .insert(window_id, self.logical_position(window_id, position));

        let Some((drag_id, target)) = self.drag else {
            return;
        };
        if drag_id != window_id {
            return;
        }

        let logical = self.logical_position(window_id, position);
        if let Some(action) = self.action_for_target(window_id, target, logical) {
            let _ = self.app.handle_action(action);
        }
    }

    fn handle_mouse_wheel(&mut self, window_id: WindowId, delta: MouseScrollDelta) {
        let Some(state) = self
            .windows
            .iter()
            .find(|state| state.window.id() == window_id)
        else {
            return;
        };
        if state.kind != WindowKind::Playlist {
            return;
        }

        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => signum(y),
            MouseScrollDelta::PixelDelta(position) => signum(position.y),
        };
        if lines == 0 {
            return;
        }

        let _ = self.app.handle_action(UiAction::Scroll(lines));
    }

    fn handle_keyboard(&mut self, window_id: WindowId, event: &KeyEvent) {
        if event.state != ElementState::Pressed || event.repeat {
            return;
        }
        // winit 0.30 reports the modifier state in its own event and the key
        // event carries none, so the host keeps the last state it was told.
        if self.modifiers.shift_key() && self.modifiers.control_key() {
            if let Key::Character(c) = &event.logical_key
                && c.eq_ignore_ascii_case("s")
            {
                self.cycle_skins();
            }
            return;
        }

        // The focus ring covers the main window only, so the focus keys are
        // the main window's keys.
        if self.window_kind(window_id) == Some(WindowKind::Main)
            && let Some(action) = focus_key_action(&event.logical_key, self.modifiers)
        {
            if action == UiAction::ActivateFocus {
                self.activate_focus();
            } else {
                let _ = self.app.handle_action(action);
            }
            return;
        }

        match event.logical_key.clone() {
            Key::Named(NamedKey::Space) => {
                let action = match self.app.player_status().state {
                    wa_core::PlaybackState::Playing => UiAction::Pause,
                    _ => UiAction::Play,
                };
                let _ = self.app.handle_action(action);
            }
            Key::Named(NamedKey::ArrowLeft) => self.seek_relative(-10.0),
            Key::Named(NamedKey::ArrowRight) => self.seek_relative(10.0),
            Key::Named(NamedKey::ArrowUp) => self.adjust_volume(0.05),
            Key::Named(NamedKey::ArrowDown) => self.adjust_volume(-0.05),
            Key::Character(c) => {
                let action = match c.to_ascii_lowercase().as_str() {
                    "z" => Some(UiAction::Previous),
                    "x" => Some(UiAction::Play),
                    "c" => Some(UiAction::Pause),
                    "v" => Some(UiAction::Stop),
                    "b" => Some(UiAction::Next),
                    "s" => Some(UiAction::ToggleShuffle),
                    "r" => Some(UiAction::CycleRepeat),
                    _ => None,
                };
                if let Some(action) = action {
                    let _ = self.app.handle_action(action);
                }
            }
            _ => {}
        }
    }

    /// Activates the focused widget.
    ///
    /// The application says what activating the focused widget means; the
    /// window buttons open their window, which only the host can do, and every
    /// other widget is activated by the application.
    fn activate_focus(&mut self) {
        let Some(action) = self.app.focus_activation() else {
            return;
        };
        match action {
            UiAction::ToggleWindow(kind) => self.toggle_window_visible(kind),
            UiAction::OpenFiles => self.open_files_dialog(),
            action => {
                let _ = self.app.handle_action(action);
            }
        }
    }

    /// The kind of the window with the id `window_id`, if the host has it.
    fn window_kind(&self, window_id: WindowId) -> Option<WindowKind> {
        self.windows
            .iter()
            .find(|state| state.window.id() == window_id)
            .map(|state| state.kind)
    }

    fn seek_relative(&mut self, seconds: f32) {
        let status = self.app.player_status();
        let Some(duration) = status.duration else {
            return;
        };
        let duration_secs = duration.as_secs_f32();
        if duration_secs <= 0.0 {
            return;
        }
        let position = (status.position.as_secs_f32() + seconds).clamp(0.0, duration_secs);
        let _ = self
            .app
            .handle_action(UiAction::Seek(position / duration_secs));
    }

    fn adjust_volume(&mut self, delta: f32) {
        let volume = (self.app.player_status().volume.get() + delta).clamp(0.0, 1.0);
        let _ = self.app.handle_action(UiAction::SetVolume(volume));
    }

    fn handle_moved(&mut self, window_id: WindowId, position: winit::dpi::PhysicalPosition<i32>) {
        let Some(index) = self
            .windows
            .iter()
            .position(|state| state.window.id() == window_id)
        else {
            return;
        };
        let size = self.windows[index].window.inner_size();
        let moving = Rect::new(
            position.x,
            position.y,
            i32::try_from(size.width).unwrap_or(0),
            i32::try_from(size.height).unwrap_or(0),
        );

        let others: Vec<Rect> = self
            .windows
            .iter()
            .filter(|state| state.window.id() != window_id)
            .filter_map(|state| {
                let other_position = state.window.outer_position().ok()?;
                let other_size = state.window.inner_size();
                Some(Rect::new(
                    other_position.x,
                    other_position.y,
                    i32::try_from(other_size.width).unwrap_or(0),
                    i32::try_from(other_size.height).unwrap_or(0),
                ))
            })
            .collect();

        let (x, y) = snap_position(moving, &others, 10);
        if (x, y) != (position.x, position.y) {
            self.windows[index]
                .window
                .set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
    }

    /// Hides or shows the window of `kind`, if it exists.
    fn toggle_window_visible(&mut self, kind: WindowKind) {
        let Some(state) = self.windows.iter().find(|state| state.kind == kind) else {
            return;
        };
        let id = state.window.id();
        let visible = !self.hidden.contains(&id);
        if visible {
            self.hidden.remove(&id);
        } else {
            self.hidden.insert(id);
        }
        state.window.set_visible(visible);
    }

    fn toggle_shade(&mut self, window_id: WindowId) {
        let Some(index) = self
            .windows
            .iter()
            .position(|state| state.window.id() == window_id)
        else {
            return;
        };

        let shaded = !self.windows[index].shaded;
        self.windows[index].shaded = shaded;

        let scale = self.logical_scale();
        let size = self.windows[index].window.inner_size();
        let (width, height) = if shaded {
            (size.width, shade_height(self.windows[index].kind) * scale)
        } else {
            let (w, h) = self.windows[index].kind.logical_size();
            (w * scale, h * scale)
        };

        let _ = self.windows[index]
            .window
            .request_inner_size(winit::dpi::PhysicalSize::new(width, height));
    }
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(err) = self.create_windows(event_loop) {
            eprintln!("rustamp: {err}");
            event_loop.exit();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::Resized(size) => {
                if let Some(state) = self
                    .windows
                    .iter_mut()
                    .find(|state| state.window.id() == window_id)
                    && let (Some(width), Some(height)) =
                        (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                {
                    let _ = state.surface.resize(width, height);
                }
            }
            WindowEvent::RedrawRequested => self.draw_window(window_id),
            WindowEvent::CursorMoved {
                position,
                device_id: _,
            } => self.handle_cursor_moved(window_id, position),
            WindowEvent::MouseInput {
                button,
                state,
                device_id: _,
            } => self.handle_mouse_input(window_id, button, state),
            WindowEvent::MouseWheel {
                delta,
                device_id: _,
                phase: _,
            } => self.handle_mouse_wheel(window_id, delta),
            WindowEvent::KeyboardInput { event, .. } => self.handle_keyboard(window_id, &event),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
            }
            WindowEvent::Moved(position) => self.handle_moved(window_id, position),
            WindowEvent::CloseRequested => {
                let kind = self
                    .windows
                    .iter()
                    .find(|state| state.window.id() == window_id)
                    .map(|state| state.kind);
                if kind == Some(WindowKind::Main) {
                    event_loop.exit();
                } else {
                    self.windows.retain(|state| state.window.id() != window_id);
                }
            }
            WindowEvent::Destroyed => {
                self.windows.retain(|state| state.window.id() != window_id);
            }
            WindowEvent::DroppedFile(path) => {
                let _ = self.app.handle_action(UiAction::AddPaths(vec![path]));
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = self
            .last_tick
            .map_or(Duration::ZERO, |last| now.duration_since(last));
        self.last_tick = Some(now);

        self.app.drain_events();
        self.app.poll_visualization();
        self.app.tick(dt);
        for event in self.app.poll_skin_loads() {
            match event {
                SkinLoadEvent::Loaded { path } => {
                    self.current_skin_path = Some(path);
                }
                SkinLoadEvent::Failed { path, error } => {
                    let path = path.display().to_string();
                    eprintln!(
                        "{}",
                        current_format(
                            StringId::ErrorSkinLoadFile,
                            &[("path", path.as_str()), ("error", error.as_str())]
                        )
                    );
                }
            }
        }

        for state in &self.windows {
            if !self.hidden.contains(&state.window.id()) {
                state.window.request_redraw();
            }
        }

        event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(16)));
    }
}

#[cfg(test)]
mod tests {
    use super::{display_scale_for, reduce_motion};

    #[test]
    fn display_scale_rounds_to_a_whole_number() {
        assert_eq!(display_scale_for(1.0), 1);
        assert_eq!(display_scale_for(2.0), 2);
        assert_eq!(display_scale_for(1.25), 1);
        assert_eq!(display_scale_for(1.5), 2);
        assert_eq!(display_scale_for(0.5), 1);
    }

    #[test]
    fn a_platform_without_the_setting_never_reduces_motion() {
        assert!(!reduce_motion(false, true));
        assert!(!reduce_motion(false, false));
    }

    #[test]
    fn the_platform_setting_decides_where_the_platform_has_one() {
        assert!(reduce_motion(true, true));
        assert!(!reduce_motion(true, false));
    }
}
