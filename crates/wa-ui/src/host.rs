//! Winit hosting: windows, snapping, shading and input.
//!
//! The pure geometry decisions — the docked layout, the edge snap and the shaded height —
//! are free functions with no window handle, so they are tested without a display. The
//! winit host only arranges the windows and forwards events to the retained model.
//!
//! The one unsafe boundary in this module is the pair of raw-handle interop impls at the
//! top of the file. Each is justified in its own doc comment; everything else is safe.

/// Which menu a button opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuTree {
    /// The main window's menu.
    Main,
    /// The playlist's add menu.
    PlaylistAdd,
    /// The playlist's remove menu.
    PlaylistRemove,
    /// The playlist's select menu.
    PlaylistSelect,
    /// The playlist's misc menu.
    PlaylistMisc,
    /// The playlist's list menu.
    PlaylistList,
}

impl MenuTree {
    /// The menu the playlist's `button` opens.
    fn of(button: crate::model::PlaylistButton) -> Self {
        match button {
            crate::model::PlaylistButton::Add => Self::PlaylistAdd,
            crate::model::PlaylistButton::Remove => Self::PlaylistRemove,
            crate::model::PlaylistButton::Select => Self::PlaylistSelect,
            crate::model::PlaylistButton::Misc => Self::PlaylistMisc,
            crate::model::PlaylistButton::List => Self::PlaylistList,
        }
    }

    /// The menu's entries.
    fn items(self, context: MenuContext) -> Vec<crate::menu::MenuItem> {
        match self {
            Self::Main => crate::menu::main_menu(&context),
            Self::PlaylistAdd => crate::menu::playlist_add_menu(),
            Self::PlaylistRemove => crate::menu::playlist_remove_menu(),
            Self::PlaylistSelect => crate::menu::playlist_select_menu(),
            Self::PlaylistMisc => crate::menu::playlist_misc_menu(),
            Self::PlaylistList => crate::menu::playlist_list_menu(),
        }
    }

    /// Where the menu opens, in the window's own pixels.
    fn x(self) -> i32 {
        match self {
            Self::Main => 6,
            Self::PlaylistAdd => 14,
            Self::PlaylistRemove => 43,
            Self::PlaylistSelect => 72,
            Self::PlaylistMisc => 101,
            Self::PlaylistList => 231,
        }
    }

    /// Where the menu opens, in the window's own pixels.
    fn y(self) -> i32 {
        match self {
            Self::Main => 12,
            Self::PlaylistAdd
            | Self::PlaylistRemove
            | Self::PlaylistSelect
            | Self::PlaylistMisc
            | Self::PlaylistList => 232 - 48,
        }
    }
}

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
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Window, WindowId, WindowLevel};

use std::path::PathBuf;

use crate::active::ActiveSkin;
use crate::app::{SkinLoadEvent, UiApp};
use crate::canvas::Rect;
use crate::error::UiError;
use crate::gpu::{Backend, GpuCanvas, GpuContext, choose_backend};
use crate::menu::{
    BINDINGS, HostCommand, MenuBinding, MenuBindingAction, MenuContext, MenuItem, MenuKey,
    MenuLayout, MenuMetrics, MenuOutcome, draw_menu, hit_test_menu, layout_menu, menu_outcome,
};
use crate::model::{HitTarget, UiAction};
use crate::scale::ScaledCanvas;
// The window vocabulary lives in the model, but the host has always owned it.
pub use crate::model::WindowKind;
use crate::skin::Skin;
use crate::software::SoftwareCanvas;
use crate::strings::{StringId, current, current_format};
use crate::widgets::round_to_i32;
use crate::windows::{
    EQ_WINDOW_SIZE, MAIN_WINDOW_SIZE, PLAYLIST_WINDOW_SIZE, SHADE_WINDOW_SIZE, VIS_WINDOW_SIZE,
    main_shade_action, main_shade_hit_test, render_equalizer, render_main, render_main_shaded,
    render_playlist, render_visualization,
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
/// `main_height` is the main window's height in logical pixels: the window
/// below it starts there, so a shaded main window moves the stack up.
#[must_use]
pub fn docked_layout(origin: (i32, i32), scale: u32, main_height: u32) -> WindowLayout {
    let scale = scale.max(1);
    let logical = |(width, height): (u32, u32)| {
        (
            i32::try_from(width.saturating_mul(scale)).unwrap_or(0),
            i32::try_from(height.saturating_mul(scale)).unwrap_or(0),
        )
    };

    let (main_w, _) = logical(MAIN_WINDOW_SIZE);
    let main_h = i32::try_from(main_height.saturating_mul(scale)).unwrap_or(0);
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

/// The top-left of a popup of `size` at `origin`, clamped to the `screen`.
///
/// The screen size is the monitor's size in physical pixels; a popup that would
/// hang off the right or the bottom edge is moved back onto it.
#[must_use]
pub fn menu_popup_position(origin: (i32, i32), size: (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let x = origin.0.clamp(0, (screen.0 - size.0).max(0));
    let y = origin.1.clamp(0, (screen.1 - size.1).max(0));
    (x, y)
}

/// The event loop turns the focus may stay outside the menu before it closes.
///
/// The focus moves to the popup that was just opened, and the compositor
/// sends the focus events a turn or two apart, so the menu waits before it
/// closes.
const FOCUS_GRACE_TURNS: u8 = 5;

/// The wait before a submenu opens under the pointer.
///
/// The pointer must rest on the entry before its submenu opens, so that a
/// pointer sweeping over the menu opens nothing.
const SUBMENU_HOVER_DELAY: Duration = Duration::from_millis(25);

/// The submenu that waits to open under the pointer.
#[derive(Debug, Clone, Copy)]
struct PendingSubmenu {
    /// The entry the pointer is over.
    index: usize,
    /// When the pointer came to rest on the entry.
    since: Instant,
}

/// The submenu that waits to open, after the pointer moved over an entry.
///
/// The wait starts over when the pointer moves to another entry, so that a
/// pointer sweeping over the menu opens nothing.
fn pending_submenu(
    current: Option<PendingSubmenu>,
    index: Option<usize>,
    now: Instant,
) -> Option<PendingSubmenu> {
    let index = index?;
    Some(match current {
        Some(pending) if pending.index == index => pending,
        _ => PendingSubmenu { index, since: now },
    })
}

/// Whether the pointer rested on the entry long enough to open its submenu.
fn submenu_hover_elapsed(pending: &PendingSubmenu, now: Instant) -> bool {
    now.saturating_duration_since(pending.since) >= SUBMENU_HOVER_DELAY
}

/// When the waiting submenu opens.
///
/// The event loop wakes up at this time, so the submenu opens as soon as
/// the pointer has rested on its entry.
fn pending_deadline(pending: &PendingSubmenu) -> Instant {
    pending.since + SUBMENU_HOVER_DELAY
}

/// The focus state of the menu after an event loop turn.
///
/// The focus leaves the window that opened the menu and arrives at the popup
/// it opened, and the compositor sends the two events a turn or two apart.
/// The menu therefore waits for the focus to settle: it stays open while the
/// focus is still moving, and closes once the focus has stayed outside it.
///
/// The result is the number of turns the focus has been outside the menu and
/// whether the menu closes now.
#[must_use]
fn focus_outside_menu_turn(turns_outside: u8, focus_in_menu: bool) -> (u8, bool) {
    if focus_in_menu {
        return (0, false);
    }
    let turns = turns_outside.saturating_add(1);
    (turns, turns > FOCUS_GRACE_TURNS)
}

/// The screen position of a menu button, in physical pixels.
///
/// The button's offset within its window is known, but the window's own place
/// on the screen is not always: Wayland does not report it and lets the
/// compositor place the popup instead. There the monitor's origin stands in
/// for the window, which keeps the popup on the screen.
#[must_use]
fn menu_button_position(
    window_position: Option<(i32, i32)>,
    monitor_origin: (i32, i32),
    offset: (i32, i32),
) -> (i32, i32) {
    let origin = window_position.unwrap_or(monitor_origin);
    (origin.0 + offset.0, origin.1 + offset.1)
}

/// The rectangle of an open menu popup, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuPopupRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

/// The index of the popup under `point`, the deepest one first.
#[must_use]
pub fn popup_target(popups: &[MenuPopupRect], point: (i32, i32)) -> Option<usize> {
    popups
        .iter()
        .enumerate()
        .rev()
        .find(|(_, rect)| {
            point.0 >= rect.x
                && point.0 < rect.x + rect.width
                && point.1 >= rect.y
                && point.1 < rect.y + rect.height
        })
        .map(|(index, _)| index)
}

/// Whether clicking the menu button should open the menu.
#[must_use]
pub fn menu_should_open(is_open: bool) -> bool {
    !is_open
}

/// The menu binding a key combination performs, if any.
///
/// The binding table is the only place the combinations live, so a hint in
/// the menu and a key that works can never drift apart.
#[must_use]
pub fn binding_for(
    key: &Key,
    physical: PhysicalKey,
    modifiers: ModifiersState,
) -> Option<MenuBindingAction> {
    BINDINGS
        .iter()
        .find(|binding| binding_matches(binding, key, physical, modifiers))
        .map(|binding| binding.action)
}

/// Whether the key combination performs the binding.
///
/// The numeric keypad's keys are matched by their key code: winit reports the
/// keypad's digits as plain characters, so only the physical key tells the
/// keypad's `1` from the number row's `1`.
fn binding_matches(
    binding: &MenuBinding,
    key: &Key,
    physical: PhysicalKey,
    modifiers: ModifiersState,
) -> bool {
    let expected = binding.accelerator.modifiers;
    if modifiers.control_key() != expected.control
        || modifiers.shift_key() != expected.shift
        || modifiers.alt_key() != expected.alt
    {
        return false;
    }
    match binding.accelerator.key {
        MenuKey::Character(expected) => match key {
            // The binding is a single character, so the pressed text must be
            // one character too.
            Key::Character(pressed) => {
                pressed.len() == 1
                    && pressed
                        .chars()
                        .next()
                        .is_some_and(|pressed| pressed.eq_ignore_ascii_case(&expected))
            }
            _ => false,
        },
        MenuKey::Left => matches!(key, Key::Named(NamedKey::ArrowLeft)),
        MenuKey::Right => matches!(key, Key::Named(NamedKey::ArrowRight)),
        MenuKey::F4 => matches!(key, Key::Named(NamedKey::F4)),
        MenuKey::Numpad1 => matches!(physical, PhysicalKey::Code(KeyCode::Numpad1)),
        MenuKey::Numpad3 => matches!(physical, PhysicalKey::Code(KeyCode::Numpad3)),
    }
}

/// The playlist index an offset reaches, clamped into the playlist.
///
/// `current` is the index of the playing entry, `length` the playlist's length and
/// `offset` the number of entries to move. A playlist with no entries has no index.
#[must_use]
pub fn clamped_index(current: usize, length: usize, offset: i32) -> Option<usize> {
    if length == 0 {
        return None;
    }
    let target = i64::try_from(current).unwrap_or(0) + i64::from(offset);
    let target = target.clamp(0, i64::try_from(length - 1).unwrap_or(0));
    usize::try_from(target).ok()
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
    if let Some(context) = GpuContext::try_acquire(event_loop.owned_display_handle()) {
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

/// One open menu level.
struct MenuPopup {
    /// The popup's window.
    window: Window,
    /// The popup's surface.
    surface: Surface<OwnedDisplayHandle, OwnedWindowHandle>,
    /// The items of this level.
    items: Vec<MenuItem>,
    /// The item indices from the root to this level.
    path: Vec<usize>,
    /// The highlighted item of this level.
    hovered: Option<usize>,
    /// The submenu that waits to open, when the pointer rests on an entry.
    pending: Option<PendingSubmenu>,
    /// The menu's layout, in logical pixels.
    layout: MenuLayout,
    /// The popup's rectangle, in physical pixels.
    rect: MenuPopupRect,
}

/// Per-window state owned by the host.
struct WindowState {
    kind: WindowKind,
    window: Window,
    surface: Surface<OwnedDisplayHandle, OwnedWindowHandle>,
    shaded: bool,
}

// The switches are unrelated: the window level, the zoom and the easy move.
// Grouping them into a struct of flags would hide which switch a flag
// belongs to.
struct Host {
    app: UiApp,
    options: HostOptions,
    /// The open menu levels, the deepest last.
    menu: Vec<MenuPopup>,
    /// Whether the windows stay above the other applications.
    always_on_top: bool,
    /// Whether the windows are drawn at twice the size.
    double_size: bool,
    /// Whether the window can be dragged from its background.
    easy_move: bool,
    /// The display's scale factor, rounded to a whole number, as set when
    /// the windows are created. `1` until then.
    display_scale: u32,
    /// The softbuffer context the windows and the menu popups draw through.
    ///
    /// One context serves every window: a second one would open a second
    /// connection to the display, which the Wayland backend cannot share
    /// with the event loop.
    context: Option<Context<OwnedDisplayHandle>>,
    windows: Vec<WindowState>,
    drag: Option<(WindowId, HitTarget)>,
    last_title_click: Option<(WindowId, Instant)>,
    last_row_click: Option<(WindowId, usize, Instant)>,
    hidden: std::collections::HashSet<WindowId>,
    cursor: HashMap<WindowId, (f32, f32)>,
    last_tick: Option<Instant>,
    /// The last modifier state the window manager reported.
    modifiers: ModifiersState,
    /// The window that has the key focus, if any.
    focused: Option<WindowId>,
    /// The event loop turns the focus has been outside the menu.
    ///
    /// The focus moves to the popup that was just opened, and the compositor
    /// sends the events a turn apart, so the menu is closed only once the
    /// focus has stayed outside it.
    focus_outside_menu: u8,
    /// The title bar button that is held down, if any.
    pressed: Option<HitTarget>,
    gpu_context: Option<GpuContext>,
    backend: Backend,
    current_skin_path: Option<PathBuf>,
}

impl Host {
    fn new(app: UiApp, options: HostOptions) -> Self {
        let always_on_top = options.always_on_top;
        Self {
            app,
            options,
            menu: Vec::new(),
            always_on_top,
            double_size: false,
            easy_move: false,
            display_scale: 1,
            context: None,
            windows: Vec::new(),
            drag: None,
            last_title_click: None,
            last_row_click: None,
            hidden: std::collections::HashSet::new(),
            cursor: HashMap::new(),
            last_tick: None,
            modifiers: ModifiersState::empty(),
            focused: None,
            focus_outside_menu: 0,
            pressed: None,
            gpu_context: None,
            backend: Backend::Software,
            current_skin_path: None,
        }
    }

    /// The user's zoom, from the configuration or the `--scale` flag.
    fn user_scale(&self) -> u32 {
        self.options.scale.max(1)
    }

    /// The layout scale: the user's zoom, doubled when the double size option
    /// is on.
    fn layout_scale(&self) -> u32 {
        self.user_scale() * if self.double_size { 2 } else { 1 }
    }

    /// The total zoom: the layout scale times the display's scale factor,
    /// so the skin is drawn large enough to fill a physical-pixel buffer.
    fn logical_scale(&self) -> u32 {
        self.layout_scale() * self.display_scale
    }

    /// The state the menu is built from.
    fn menu_context(&self) -> MenuContext {
        let status = self.app.player_status();
        MenuContext {
            time_mode: self.app.model().time_mode,
            always_on_top: self.always_on_top,
            double_size: self.double_size,
            easy_move: self.easy_move,
            repeat: status.repeat,
            shuffle: status.shuffle,
        }
    }

    /// Closes every open menu level.
    fn close_menu(&mut self) {
        for popup in &self.menu {
            // The pointer's position belongs to the window it was measured in,
            // and the next popup may reuse the window's id.
            self.cursor.remove(&popup.window.id());
        }
        self.menu.clear();
        self.focus_outside_menu = 0;
    }

    /// Drops the popup of `window_id` from the stack, if it is one.
    ///
    /// A popup the window manager closed must not stay in the stack, or the
    /// menu would keep a level whose window is gone.
    fn drop_popup(&mut self, window_id: WindowId) {
        self.cursor.remove(&window_id);
        self.menu.retain(|popup| popup.window.id() != window_id);
    }

    /// The index of the menu level the window `window_id` shows, if any.
    fn menu_level(&self, window_id: WindowId) -> Option<usize> {
        self.menu
            .iter()
            .position(|popup| popup.window.id() == window_id)
    }

    /// Handles a press on a window's title bar.
    ///
    /// The title bar drags the window, and a double click on it folds the
    /// window away or brings it back.
    fn handle_title_bar_press(&mut self, window_id: WindowId) {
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
    }

    /// Opens the main menu below the menu button.
    fn open_menu(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId) {
        self.open_menu_tree(event_loop, window_id, MenuTree::Main);
    }

    /// Opens a menu below a button of a window.
    fn open_menu_tree(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        tree: MenuTree,
    ) {
        self.close_menu();
        let items = tree.items(self.menu_context());
        let Some(state) = self
            .windows
            .iter()
            .find(|state| state.window.id() == window_id)
        else {
            return;
        };
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1);
        // The menu opens under the button it belongs to. Wayland does not
        // report where the window is, so the button's place on the screen
        // falls back to the monitor's origin.
        let origin = state
            .window
            .outer_position()
            .ok()
            .map(|position| (position.x, position.y));
        let position = menu_button_position(
            origin,
            self.screen_rect().0,
            (tree.x() * scale, tree.y() * scale),
        );
        self.create_menu_popup(event_loop, items, Vec::new(), position, true);
    }

    /// Opens the submenu of the item at `index` of the level `level`.
    fn open_submenu(&mut self, event_loop: &ActiveEventLoop, level: usize, index: usize) {
        // The submenu opens now: nothing waits for it any more.
        self.cancel_pending_submenu(level);
        let Some(popup) = self.menu.get(level) else {
            return;
        };
        let Some(MenuItem::Submenu { items, .. }) = popup.items.get(index) else {
            return;
        };
        let items = items.clone();
        let item_rect = popup.layout.items[index];
        let parent = popup.rect;
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1);
        let position = (parent.x + parent.width, parent.y + item_rect.y * scale);
        let mut path = popup.path.clone();
        path.push(index);
        // A parent has one submenu at a time, so the level that is open is
        // closed before the new one is built.
        self.menu.truncate(level + 1);
        self.create_menu_popup(event_loop, items, path, position, false);
    }

    /// Creates the window of a menu level.
    fn create_menu_popup(
        &mut self,
        event_loop: &ActiveEventLoop,
        items: Vec<MenuItem>,
        path: Vec<usize>,
        position: (i32, i32),
        active: bool,
    ) {
        let layout = layout_menu(&items, &MenuMetrics::default());
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1);
        let size = (layout.width * scale, layout.height * scale);
        // The popup stays on the monitor the main window is on, so the
        // clamp uses the monitor's own rectangle, not the desktop's.
        let (origin, screen) = self.screen_rect();
        let (x, y) =
            menu_popup_position((position.0 - origin.0, position.1 - origin.1), size, screen);
        let (x, y) = (x + origin.0, y + origin.1);

        let mut attributes = Window::default_attributes()
            .with_title("rustamp")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(winit::dpi::PhysicalSize::new(
                u32::try_from(size.0.max(1)).unwrap_or(1),
                u32::try_from(size.1.max(1)).unwrap_or(1),
            ))
            .with_position(winit::dpi::PhysicalPosition::new(x, y))
            .with_window_level(if self.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
        if active {
            attributes = attributes.with_active(true);
        }

        let Ok(window) = event_loop.create_window(attributes) else {
            return;
        };
        // The popup takes the key focus, so the keyboard drives the menu.
        // Not every window manager gives a new window the focus, and the
        // menu works without it.
        window.focus_window();
        let Some(surface) = self.popup_surface(&window) else {
            // A popup without a surface cannot be drawn, and an empty window
            // on the screen is worse than no menu at all.
            window.set_visible(false);
            return;
        };

        self.menu.push(MenuPopup {
            window,
            surface,
            items,
            path,
            hovered: None,
            pending: None,
            layout,
            rect: MenuPopupRect {
                x,
                y,
                width: size.0,
                height: size.1,
            },
        });
        // The popup may take the focus from the window that opened the menu,
        // so the wait for that starts over.
        self.focus_outside_menu = 0;
    }

    /// The size of the monitor the main window is on, in physical pixels.
    fn screen_rect(&self) -> ((i32, i32), (i32, i32)) {
        let Some(state) = self
            .windows
            .iter()
            .find(|state| state.kind == WindowKind::Main)
        else {
            return ((0, 0), (1920, 1080));
        };
        if let Some(monitor) = state.window.current_monitor() {
            let size = monitor.size();
            let origin = monitor.position();
            return (
                (origin.x, origin.y),
                (
                    i32::try_from(size.width).unwrap_or(1920),
                    i32::try_from(size.height).unwrap_or(1080),
                ),
            );
        }
        let size = state.window.inner_size();
        (
            (0, 0),
            (
                i32::try_from(size.width).unwrap_or(1920),
                i32::try_from(size.height).unwrap_or(1080),
            ),
        )
    }

    /// Creates the drawing surface of a menu popup.
    ///
    /// The popup draws through the same context as the windows: a second
    /// context would open a second connection to the display, which the
    /// Wayland backend cannot share with the event loop.
    fn popup_surface(
        &self,
        window: &Window,
    ) -> Option<Surface<OwnedDisplayHandle, OwnedWindowHandle>> {
        let context = self.context.as_ref()?;
        let window_handle = OwnedWindowHandle(window.window_handle().ok()?.as_raw());
        let mut surface = Surface::new(context, window_handle).ok()?;
        let size = window.inner_size();
        if let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        {
            let _ = surface.resize(width, height);
        }
        Some(surface)
    }

    fn create_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<(), UiError> {
        if !self.windows.is_empty() {
            return Ok(());
        }

        // The layout is in user-scale logical pixels. The display's scale
        // factor is only known once a window exists, so the windows are
        // created at that size and corrected to physical pixels below.
        let layout = docked_layout((0, 0), self.layout_scale(), MAIN_WINDOW_SIZE.1);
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
        // The popups draw through the same context as the windows.
        self.context = Some(context);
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
        let shaded = self.windows[index].shaded;
        // The main window keeps the highlight while its menu is open, the way
        // the original keeps the owner of a popup highlighted.
        let active =
            self.focused == Some(window_id) || (kind == WindowKind::Main && !self.menu.is_empty());
        match kind {
            WindowKind::Main => {
                if shaded {
                    render_main_shaded(&mut canvas, model, &skin, scale, active, self.pressed);
                } else {
                    render_main(
                        &mut canvas,
                        model,
                        &skin,
                        scale,
                        active,
                        false,
                        self.pressed,
                    );
                }
            }
            WindowKind::Equalizer => render_equalizer(&mut canvas, model, &skin, scale, shaded),
            WindowKind::Playlist => render_playlist(&mut canvas, model, &skin, scale, shaded),
            WindowKind::Visualization => {
                let vis = self.app.render_vis_plugin(&model.spectrum);
                render_visualization(&mut canvas, model, &skin, scale, vis.as_ref(), shaded);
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
        let shaded = state.shaded;
        let mut canvas = match GpuCanvas::new(&state.window, context, (width.get(), height.get())) {
            Ok(canvas) => canvas,
            Err(err) => {
                eprintln!("rustamp: cannot create GPU canvas: {err}");
                return false;
            }
        };
        let model = self.app.model();
        let skin = self.app.active_skin();
        // The main window keeps the highlight while its menu is open, the way
        // the original keeps the owner of a popup highlighted.
        let active =
            self.focused == Some(window_id) || (kind == WindowKind::Main && !self.menu.is_empty());
        match kind {
            WindowKind::Main => {
                if shaded {
                    render_main_shaded(&mut canvas, model, &skin, scale, active, self.pressed);
                } else {
                    render_main(
                        &mut canvas,
                        model,
                        &skin,
                        scale,
                        active,
                        false,
                        self.pressed,
                    );
                }
            }
            WindowKind::Equalizer => render_equalizer(&mut canvas, model, &skin, scale, shaded),
            WindowKind::Playlist => render_playlist(&mut canvas, model, &skin, scale, shaded),
            WindowKind::Visualization => {
                let vis = self.app.render_vis_plugin(&model.spectrum);
                render_visualization(&mut canvas, model, &skin, scale, vis.as_ref(), shaded);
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
        let scale = self.layout_scale() as f32;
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
            WindowKind::Main => {
                if state.shaded {
                    main_shade_hit_test(x, y)
                } else {
                    crate::windows::main_hit_test(x, y, skin)
                }
            }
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
            WindowKind::Main => {
                if state.shaded {
                    main_shade_action(target, x)
                } else {
                    crate::windows::main_action(target, x, skin)
                }
            }
            WindowKind::Equalizer => crate::windows::equalizer_action(target, x, y, skin),
            WindowKind::Playlist => crate::windows::playlist_action(target, x, y, skin),
            WindowKind::Visualization => crate::windows::visualization_action(target, x, y, skin),
        }
    }

    fn handle_mouse_input(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        button: MouseButton,
        state: ElementState,
    ) {
        self.handle_mouse_press(event_loop, window_id, button, state);
    }

    /// Handles a press of the mouse.
    fn handle_mouse_press(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        button: MouseButton,
        state: ElementState,
    ) {
        if state == ElementState::Released {
            self.pressed = None;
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
            // Easy move lets the window be dragged from its background.
            if self.easy_move
                && self.window_kind(window_id) == Some(WindowKind::Main)
                && let Some(state) = self
                    .windows
                    .iter()
                    .find(|state| state.window.id() == window_id)
            {
                let _ = state.window.drag_window();
            }
            return;
        };

        self.pressed = match target {
            HitTarget::MenuButton
            | HitTarget::MinimizeButton
            | HitTarget::ShadeButton
            | HitTarget::CloseButton => Some(target),
            _ => None,
        };

        if self.handle_title_bar_button(event_loop, window_id, target) {
            return;
        }

        // The playlist's buttons open the menus of the classic.
        if let HitTarget::PlaylistButton(button) = target {
            self.open_menu_tree(event_loop, window_id, MenuTree::of(button));
            return;
        }

        if matches!(target, HitTarget::TitleBar) {
            self.handle_title_bar_press(window_id);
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

    /// Carries out what a menu entry asks for.
    fn perform(&mut self, event_loop: &ActiveEventLoop, outcome: MenuOutcome) {
        match outcome {
            MenuOutcome::Action(action) => {
                let _ = self.app.handle_action(action);
            }
            MenuOutcome::Host(command) => self.perform_host_command(event_loop, command),
        }
    }

    /// Carries out a command only the host can perform.
    fn perform_host_command(&mut self, event_loop: &ActiveEventLoop, command: HostCommand) {
        match command {
            HostCommand::OpenFilesAndPlay => self.open_files_dialog_and_play(),
            HostCommand::AddFilesToPlaylist => self.open_files_dialog_and_add(),
            HostCommand::OpenSkinDialog => self.open_skin_dialog(),
            HostCommand::LoadBuiltinSkin => self.load_builtin_skin(),
            HostCommand::SetAlwaysOnTop(on) => self.set_always_on_top(on),
            HostCommand::SetDoubleSize(on) => self.set_double_size(on),
            HostCommand::SetEasyMove(on) => self.set_easy_move(on),
            HostCommand::ToggleWindow(kind) => self.toggle_window_visible(kind),
            HostCommand::SeekRelative(seconds) => self.seek_relative(seconds),
            HostCommand::PlayOffset(offset) => self.play_offset(offset),
            HostCommand::PlayFirst => self.play_index(0),
            HostCommand::PlayLast => self.play_last(),
            HostCommand::Quit => event_loop.exit(),
        }
    }

    /// Opens the file dialog and plays the chosen files.
    fn open_files_dialog_and_play(&mut self) {
        let Some(paths) = rfd::FileDialog::new().pick_files() else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        let _ = self.app.handle_action(UiAction::AddPaths(paths));
        let _ = self.app.handle_action(UiAction::PlayIndex(0));
    }

    /// Opens the file dialog and adds the chosen files to the playlist.
    fn open_files_dialog_and_add(&mut self) {
        let Some(paths) = rfd::FileDialog::new().pick_files() else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        let _ = self.app.handle_action(UiAction::AddPaths(paths));
    }

    /// Opens the skin dialog and loads the chosen skin.
    fn open_skin_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Winamp skin", &["wsz", "wal", "zip"])
            .pick_file()
        else {
            return;
        };
        self.app.request_skin_load(path);
    }

    /// Loads the skin that ships with the application.
    fn load_builtin_skin(&mut self) {
        let Ok(skin) = wa_skin::embedded_default() else {
            return;
        };
        self.app.set_active_skin(ActiveSkin::from_skin(skin));
    }

    /// The pointer's position in a menu popup, in logical pixels.
    ///
    /// The popups live on the same monitor as the main window, so the
    /// display's scale factor is the same.
    fn menu_position(&self, position: winit::dpi::PhysicalPosition<f64>) -> (f32, f32) {
        let factor = f64::from(self.display_scale);
        let scale = self.layout_scale() as f32;
        // The pointer's position in a whole pixel is exact for any position a
        // window can have.
        #[allow(clippy::cast_possible_truncation)]
        let x = (position.x / factor) as f32 / scale;
        #[allow(clippy::cast_possible_truncation)]
        let y = (position.y / factor) as f32 / scale;
        (x, y)
    }

    /// Handles a press outside the open menu.
    ///
    /// The menu closes and the click is consumed, so it does not press the
    /// widget underneath. A press on the menu button toggles the menu.
    fn handle_click_outside_menu(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId) {
        let on_menu_button = self
            .cursor
            .get(&window_id)
            .copied()
            .and_then(|position| self.hit_test(window_id, position))
            .is_some_and(|target| matches!(target, HitTarget::MenuButton));
        if on_menu_button {
            self.handle_title_bar_button(event_loop, window_id, HitTarget::MenuButton);
        } else {
            self.close_menu();
        }
    }

    /// Handles a click on one of the title bar's buttons.
    ///
    /// Returns `true` when the click was one of them.
    fn handle_title_bar_button(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        target: HitTarget,
    ) -> bool {
        match target {
            HitTarget::MenuButton => {
                if menu_should_open(!self.menu.is_empty()) {
                    self.open_menu(event_loop, window_id);
                } else {
                    self.close_menu();
                }
                true
            }
            HitTarget::MinimizeButton => {
                self.close_menu();
                if let Some(state) = self
                    .windows
                    .iter()
                    .find(|state| state.window.id() == window_id)
                {
                    state.window.set_minimized(true);
                }
                true
            }
            HitTarget::ShadeButton => {
                self.close_menu();
                self.toggle_shade(window_id);
                true
            }
            HitTarget::CloseButton => {
                self.close_menu();
                self.close_window(event_loop, window_id);
                true
            }
            _ => false,
        }
    }

    /// Closes the window of `window_id`.
    ///
    /// The main window's close button ends the application; the other
    /// windows' close buttons hide them, and the main window's toggles bring
    /// them back.
    fn close_window(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId) {
        let Some(state) = self
            .windows
            .iter()
            .find(|state| state.window.id() == window_id)
        else {
            return;
        };
        if state.kind == WindowKind::Main {
            event_loop.exit();
            return;
        }
        let id = state.window.id();
        self.hidden.insert(id);
        state.window.set_visible(false);
    }

    /// Handles the pointer moving over a menu level.
    fn handle_menu_hover(&mut self, level: usize, position: (f32, f32)) {
        let Some(popup) = self.menu.get(level) else {
            return;
        };
        let index = hit_test_menu(
            &popup.layout,
            round_to_i32(position.0),
            round_to_i32(position.1),
        );
        let submenu = index.and_then(|index| match &popup.items[index] {
            MenuItem::Submenu { .. } => Some(index),
            _ => None,
        });
        if let Some(popup) = self.menu.get_mut(level) {
            popup.hovered = index;
        }
        // The submenu that is already open, if it is this one: the pointer
        // moving over the same entry must not tear the popup down and build
        // it again.
        let open = self
            .menu
            .get(level + 1)
            .and_then(|child| child.path.last().copied());
        if open == submenu {
            // The submenu of the entry under the pointer is open already, so
            // nothing waits for it.
            self.arm_pending_submenu(level, None);
            return;
        }
        // The pointer left the deeper levels.
        self.menu.truncate(level + 1);
        // The submenu of the entry under the pointer waits for the pointer to
        // rest on it, so that a pointer sweeping over the menu opens nothing.
        self.arm_pending_submenu(level, submenu);
    }

    /// Arms the submenu that waits for the pointer to rest on its entry.
    ///
    /// Only the level under the pointer waits: the pointer moving to another
    /// level cancels the wait.
    fn arm_pending_submenu(&mut self, level: usize, index: Option<usize>) {
        let now = Instant::now();
        for (other, popup) in self.menu.iter_mut().enumerate() {
            popup.pending = if other == level {
                pending_submenu(popup.pending, index, now)
            } else {
                None
            };
        }
    }

    /// Cancels the submenu that waits for the pointer to rest on an entry.
    fn cancel_pending_submenu(&mut self, level: usize) {
        if let Some(popup) = self.menu.get_mut(level) {
            popup.pending = None;
        }
    }

    /// Cancels every submenu that waits for the pointer.
    ///
    /// The keyboard and the mouse take turns at the menu, so a wait that the
    /// pointer started does not survive either of them.
    fn cancel_pending_submenus(&mut self) {
        for popup in &mut self.menu {
            popup.pending = None;
        }
    }

    /// Handles the pointer leaving a menu level.
    ///
    /// A submenu that waits for the pointer must not open once the pointer
    /// is gone.
    fn handle_cursor_left(&mut self, window_id: WindowId) {
        if let Some(level) = self.menu_level(window_id) {
            self.cancel_pending_submenu(level);
        }
    }

    /// Opens the submenu under the pointer, once the pointer has rested on it.
    ///
    /// Returns the time the next waiting submenu is due.
    fn open_pending_submenu(
        &mut self,
        event_loop: &ActiveEventLoop,
        now: Instant,
    ) -> Option<Instant> {
        let due = self.menu.iter().enumerate().find_map(|(level, popup)| {
            let pending = popup.pending?;
            submenu_hover_elapsed(&pending, now).then_some((level, pending.index))
        });
        if let Some((level, index)) = due {
            self.open_submenu(event_loop, level, index);
        }
        self.menu
            .iter()
            .filter_map(|popup| popup.pending)
            .map(|pending| pending_deadline(&pending))
            .min()
    }

    /// Handles a click in a menu level.
    fn handle_menu_click(
        &mut self,
        event_loop: &ActiveEventLoop,
        level: usize,
        position: (f32, f32),
    ) {
        let Some(popup) = self.menu.get(level) else {
            return;
        };
        let Some(index) = hit_test_menu(
            &popup.layout,
            round_to_i32(position.0),
            round_to_i32(position.1),
        ) else {
            return;
        };
        let Some(item) = popup.items.get(index).cloned() else {
            return;
        };
        // The click acts now, so the pointer no longer waits for a submenu to
        // open.
        self.cancel_pending_submenus();
        match item {
            MenuItem::Separator => {}
            MenuItem::Command(command) => {
                let Some(outcome) = menu_outcome(command, &self.menu_context()) else {
                    return;
                };
                self.close_menu();
                self.perform(event_loop, outcome);
            }
            MenuItem::Submenu { .. } => self.open_submenu(event_loop, level, index),
        }
    }

    /// Handles a key in a menu level.
    fn handle_menu_key(&mut self, event_loop: &ActiveEventLoop, level: usize, event: &KeyEvent) {
        // winit sends the release of a key too, and only the press acts.
        if event.state != ElementState::Pressed || event.repeat {
            return;
        }
        match event.logical_key {
            Key::Named(NamedKey::Escape) => {
                // Escape closes every menu, the submenu it is in as well.
                self.close_menu();
            }
            Key::Named(NamedKey::ArrowDown) => self.move_highlight(level, 1),
            Key::Named(NamedKey::ArrowUp) => self.move_highlight(level, -1),
            Key::Named(NamedKey::Enter) => self.activate_highlighted(event_loop, level),
            _ => {}
        }
    }

    /// Performs the highlighted entry of a menu level.
    fn activate_highlighted(&mut self, event_loop: &ActiveEventLoop, level: usize) {
        let Some(popup) = self.menu.get(level) else {
            return;
        };
        let Some(index) = popup.hovered else {
            return;
        };
        let Some(item) = popup.items.get(index).cloned() else {
            return;
        };
        // The key acts now, so the pointer no longer waits for a submenu to
        // open.
        self.cancel_pending_submenus();
        match item {
            MenuItem::Separator => {}
            MenuItem::Command(command) => {
                let Some(outcome) = menu_outcome(command, &self.menu_context()) else {
                    return;
                };
                self.close_menu();
                self.perform(event_loop, outcome);
            }
            MenuItem::Submenu { .. } => self.open_submenu(event_loop, level, index),
        }
    }

    /// Moves the highlight of a menu level to the next entry.
    fn move_highlight(&mut self, level: usize, delta: i32) {
        let Some(popup) = self.menu.get(level) else {
            return;
        };
        let count = i64::try_from(popup.items.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        // Nothing is highlighted yet: the first step lands on the first entry,
        // or on the last one when the highlight moves up.
        let start = popup
            .hovered
            .map_or(if delta > 0 { -1_i64 } else { 0_i64 }, |index| {
                i64::try_from(index).unwrap_or(0)
            });
        let mut index = start;
        for _ in 0..count {
            index = (index + i64::from(delta)).rem_euclid(count);
            let Some(item) = popup.items.get(usize::try_from(index).unwrap_or(0)) else {
                continue;
            };
            if matches!(item, MenuItem::Separator) {
                continue;
            }
            if let Some(popup) = self.menu.get_mut(level) {
                popup.hovered = Some(usize::try_from(index).unwrap_or(0));
            }
            // The keyboard drives the menu now, so the pointer no longer
            // waits for a submenu to open.
            self.cancel_pending_submenus();
            return;
        }
    }

    /// Draws a menu level into its popup's surface.
    fn draw_menu_popup(&mut self, index: usize) {
        let Some(popup) = self.menu.get(index) else {
            return;
        };
        let size = popup.window.inner_size();
        let Some(width) = NonZeroU32::new(size.width) else {
            return;
        };
        let Some(height) = NonZeroU32::new(size.height) else {
            return;
        };

        let items = popup.items.clone();
        let layout = popup.layout.clone();
        let hovered = popup.hovered;
        let context = self.menu_context();
        let skin = self.app.active_skin();
        let scale = self.logical_scale();

        let mut canvas = SoftwareCanvas::new(width.get(), height.get());
        {
            let mut scaled = ScaledCanvas::new(&mut canvas, scale);
            draw_menu(
                &mut scaled,
                &items,
                &layout,
                &context,
                hovered,
                skin.palette,
            );
        }

        let popup = &mut self.menu[index];
        if popup.surface.resize(width, height).is_err() {
            return;
        }
        let Ok(mut buffer) = popup.surface.buffer_mut() else {
            return;
        };
        for (slot, chunk) in buffer.iter_mut().zip(canvas.pixels().as_chunks::<4>().0) {
            let (r, g, b, a) = (chunk[0], chunk[1], chunk[2], chunk[3]);
            *slot =
                (u32::from(a) << 24) | (u32::from(b) << 16) | (u32::from(g) << 8) | u32::from(r);
        }
        let _ = buffer.present();
    }

    /// Keeps the windows above the other applications, or not.
    fn set_always_on_top(&mut self, on: bool) {
        self.always_on_top = on;
        let level = if on {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        for state in &self.windows {
            state.window.set_window_level(level);
        }
        for popup in &self.menu {
            popup.window.set_window_level(level);
        }
    }

    /// Draws the windows at twice the size, or at the user's zoom.
    fn set_double_size(&mut self, on: bool) {
        self.double_size = on;
        // The pointer's position is stored in skin pixels, so the ones cached
        // for the old scale are stale.
        self.cursor.clear();
        self.relayout_windows();
    }

    /// Lets the window be dragged from its background, or not.
    fn set_easy_move(&mut self, on: bool) {
        self.easy_move = on;
    }

    /// Stacks the windows again at the current scale, keeping the main
    /// window's place.
    fn relayout_windows(&mut self) {
        let Some(index) = self
            .windows
            .iter()
            .position(|state| state.kind == WindowKind::Main)
        else {
            return;
        };
        let Ok(position) = self.windows[index].window.outer_position() else {
            return;
        };
        let display = i32::try_from(self.display_scale).unwrap_or(1);
        let origin = (position.x / display, position.y / display);
        let main_height = if self.windows[index].shaded {
            SHADE_WINDOW_SIZE.1
        } else {
            MAIN_WINDOW_SIZE.1
        };
        let layout = docked_layout(origin, self.layout_scale(), main_height);

        for state in &self.windows {
            let rect = match state.kind {
                WindowKind::Main => layout.main,
                WindowKind::Equalizer => layout.eq,
                WindowKind::Playlist => layout.playlist,
                WindowKind::Visualization => layout.vis,
            };
            let _ = state
                .window
                .request_inner_size(winit::dpi::PhysicalSize::new(
                    u32::try_from(rect.width.max(1)).unwrap_or(1)
                        * u32::try_from(display).unwrap_or(1),
                    u32::try_from(rect.height.max(1)).unwrap_or(1)
                        * u32::try_from(display).unwrap_or(1),
                ));
            state
                .window
                .set_outer_position(winit::dpi::PhysicalPosition::new(
                    rect.x * display,
                    rect.y * display,
                ));
        }
    }

    /// Plays the playlist entry an offset away from the playing one.
    fn play_offset(&mut self, offset: i32) {
        let status = self.app.player_status();
        let Some(current) = status.current_index else {
            self.play_index(0);
            return;
        };
        let Some(index) = clamped_index(current, status.playlist_length, offset) else {
            return;
        };
        self.play_index(index);
    }

    /// Plays the last playlist entry.
    fn play_last(&mut self) {
        let length = self.app.player_status().playlist_length;
        if length == 0 {
            return;
        }
        self.play_index(length - 1);
    }

    /// Plays the playlist entry at `index`.
    fn play_index(&mut self, index: usize) {
        let _ = self.app.handle_action(UiAction::PlayIndex(index));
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

    fn handle_keyboard(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: &KeyEvent,
    ) {
        if event.state != ElementState::Pressed || event.repeat {
            return;
        }
        // winit 0.30 reports the modifier state in its own event and the key
        // event carries none, so the host keeps the last state it was told.
        // Cycling the skins is not one of the menu's shortcuts, so it is
        // handled before the table; the other combinations belong to it.
        if self.modifiers.shift_key()
            && self.modifiers.control_key()
            && let Key::Character(c) = &event.logical_key
            && c.eq_ignore_ascii_case("s")
        {
            self.cycle_skins();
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

        // The shortcuts the menu advertises.
        if let Some(action) = binding_for(&event.logical_key, event.physical_key, self.modifiers) {
            self.perform_binding(event_loop, action);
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
            Key::Named(NamedKey::ArrowUp) => self.adjust_volume(0.05),
            Key::Named(NamedKey::ArrowDown) => self.adjust_volume(-0.05),
            _ => {}
        }
    }

    /// Performs what a key combination asks for.
    fn perform_binding(&mut self, event_loop: &ActiveEventLoop, action: MenuBindingAction) {
        match action {
            MenuBindingAction::Command(command) => {
                let Some(outcome) = menu_outcome(command, &self.menu_context()) else {
                    return;
                };
                self.perform(event_loop, outcome);
            }
            MenuBindingAction::ToggleTimeMode => {
                let _ = self.app.handle_action(UiAction::ToggleTimeMode);
            }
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

        // The windows below the main window move up to its new bottom edge,
        // the way the classic stacks them.
        self.relayout_windows();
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
            WindowEvent::RedrawRequested => {
                if let Some(level) = self.menu_level(window_id) {
                    self.draw_menu_popup(level);
                } else {
                    self.draw_window(window_id);
                }
            }
            WindowEvent::Focused(focused) => {
                if focused {
                    self.focused = Some(window_id);
                } else if self.focused == Some(window_id) {
                    // Only the window that had the key focus can lose it.
                    // winit sends a synthetic `Focused(false)` for every new
                    // window, and that one must not close the menu that the
                    // new window belongs to.
                    self.focused = None;
                    // The focus may move to another popup of the same menu,
                    // so the menu is closed once the focus has stayed outside
                    // it.
                    self.focus_outside_menu = 1;
                }
            }
            WindowEvent::CursorMoved {
                position,
                device_id: _,
            } => {
                if let Some(level) = self.menu_level(window_id) {
                    let logical = self.menu_position(position);
                    self.cursor.insert(window_id, logical);
                    self.handle_menu_hover(level, logical);
                } else {
                    // The pointer left the menu, so nothing waits for it.
                    self.cancel_pending_submenus();
                    self.handle_cursor_moved(window_id, position);
                }
            }
            WindowEvent::MouseInput {
                button,
                state,
                device_id: _,
            } => {
                if let Some(level) = self.menu_level(window_id) {
                    if button == MouseButton::Left
                        && state == ElementState::Pressed
                        && let Some(position) = self.cursor.get(&window_id).copied()
                    {
                        self.handle_menu_click(event_loop, level, position);
                    }
                } else if !self.menu.is_empty() && state == ElementState::Pressed {
                    // A click outside the menu closes it and does not press the
                    // widget underneath.
                    self.handle_click_outside_menu(event_loop, window_id);
                } else {
                    self.handle_mouse_input(event_loop, window_id, button, state);
                }
            }
            WindowEvent::CursorLeft { device_id: _ } => self.handle_cursor_left(window_id),
            WindowEvent::MouseWheel {
                delta,
                device_id: _,
                phase: _,
            } => self.handle_mouse_wheel(window_id, delta),
            WindowEvent::KeyboardInput { event, .. } => {
                // The keys go to the root popup, but they belong to the
                // deepest open level, the one the pointer is in.
                if self.menu.is_empty() {
                    self.handle_keyboard(event_loop, window_id, &event);
                } else {
                    let level = self.menu.len() - 1;
                    self.handle_menu_key(event_loop, level, &event);
                }
            }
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
                self.drop_popup(window_id);
            }
            WindowEvent::Destroyed => {
                self.windows.retain(|state| state.window.id() != window_id);
                self.drop_popup(window_id);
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

        // The menu closes when the focus left it, unless the focus moved to
        // another popup of the same menu. The compositor sends the focus
        // events a turn apart, so the menu waits before it closes.
        if !self.menu.is_empty() && self.focus_outside_menu > 0 {
            let focus_in_menu = self
                .focused
                .is_some_and(|window_id| self.menu_level(window_id).is_some());
            let (turns, close) = focus_outside_menu_turn(self.focus_outside_menu, focus_in_menu);
            self.focus_outside_menu = turns;
            if close {
                self.close_menu();
            }
        }

        // The submenu under the pointer opens once the pointer has rested on
        // it, so that a pointer sweeping over the menu opens nothing.
        let due = self.open_pending_submenu(event_loop, now);

        for state in &self.windows {
            if !self.hidden.contains(&state.window.id()) {
                state.window.request_redraw();
            }
        }
        // The popups are redrawn too, so the highlighted item follows the
        // pointer and the keyboard.
        for popup in &self.menu {
            popup.window.request_redraw();
        }

        // The next turn comes when the next submenu is due, or at the next
        // tick, whichever comes first.
        let tick = now + Duration::from_millis(16);
        let wake = due.map_or(tick, |due| due.clamp(now, tick));
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        FOCUS_GRACE_TURNS, display_scale_for, focus_outside_menu_turn, menu_button_position,
        pending_deadline, pending_submenu, reduce_motion, submenu_hover_elapsed,
    };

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

    #[test]
    fn the_menu_opens_under_its_button() {
        assert_eq!(
            menu_button_position(Some((100, 200)), (0, 0), (6, 12)),
            (106, 212)
        );
    }

    #[test]
    fn the_menu_opens_on_the_screen_when_the_window_does_not_report_its_place() {
        assert_eq!(menu_button_position(None, (1920, 0), (6, 12)), (1926, 12));
    }

    #[test]
    fn the_menu_stays_open_while_the_focus_moves_to_the_popup() {
        // The focus leaves the window that opened the menu and arrives at the
        // popup a turn or two later, so the menu must survive the turns in
        // between.
        let (turns, close) = focus_outside_menu_turn(FOCUS_GRACE_TURNS - 1, false);
        assert!(!close, "the menu closed while the focus was still moving");
        assert_eq!(focus_outside_menu_turn(turns, true), (0, false));
    }

    #[test]
    fn the_menu_closes_once_the_focus_stays_outside_it() {
        let (turns, close) = focus_outside_menu_turn(FOCUS_GRACE_TURNS, false);
        assert!(close, "the menu stayed open after the focus left it");
        assert_eq!(turns, FOCUS_GRACE_TURNS + 1);
    }

    #[test]
    fn the_wait_starts_over_when_the_pointer_moves_to_another_entry() {
        let start = Instant::now();
        let pending = pending_submenu(None, Some(1), start).expect("the entry waits to open");
        let later = start + Duration::from_millis(10);
        let moved =
            pending_submenu(Some(pending), Some(2), later).expect("the entry waits to open");
        assert_eq!(
            moved.since, later,
            "the wait must start over when the pointer moves on"
        );
    }

    #[test]
    fn the_wait_keeps_running_while_the_pointer_stays_on_the_entry() {
        let start = Instant::now();
        let pending = pending_submenu(None, Some(1), start).expect("the entry waits to open");
        let later = start + Duration::from_millis(10);
        let stayed =
            pending_submenu(Some(pending), Some(1), later).expect("the entry waits to open");
        assert_eq!(
            stayed.since, start,
            "the wait must not start over while the pointer stays put"
        );
    }

    #[test]
    fn nothing_waits_when_the_pointer_leaves_the_submenu_entries() {
        let start = Instant::now();
        let pending = pending_submenu(None, Some(1), start).expect("the entry waits to open");
        assert!(
            pending_submenu(Some(pending), None, start).is_none(),
            "nothing must wait when the pointer is not over a submenu entry"
        );
    }

    #[test]
    fn the_event_loop_wakes_up_when_the_submenu_is_due() {
        let start = Instant::now();
        let pending = pending_submenu(None, Some(1), start).expect("the entry waits to open");
        assert_eq!(
            pending_deadline(&pending),
            start + Duration::from_millis(25),
            "the event loop must wake up when the submenu opens"
        );
    }

    #[test]
    fn a_submenu_opens_only_after_the_pointer_rested_on_it() {
        let start = Instant::now();
        let pending = pending_submenu(None, Some(1), start).expect("the entry waits to open");
        assert!(
            !submenu_hover_elapsed(&pending, start + Duration::from_millis(24)),
            "the submenu opened before the pointer rested on the entry"
        );
        assert!(
            submenu_hover_elapsed(&pending, start + Duration::from_millis(25)),
            "the submenu did not open after the pointer rested on the entry"
        );
    }
}
