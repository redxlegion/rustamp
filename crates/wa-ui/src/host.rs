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
use std::sync::{Arc, Mutex};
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
use crate::gpu::{Backend, BackendChoice, GpuCanvas, GpuContext, choose_backend};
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

/// The place of every window after the group moved by the delta.
///
/// The windows of the group move with the dragged one, the other windows
/// keep their place.
pub fn group_places(
    places: &[(i32, i32)],
    groups: &[usize],
    group: usize,
    delta: (i32, i32),
) -> Vec<(i32, i32)> {
    places
        .iter()
        .zip(groups)
        .map(|(place, other)| {
            if *other == group {
                (place.0 + delta.0, place.1 + delta.1)
            } else {
                *place
            }
        })
        .collect()
}

/// Tells whether the user moved the window.
///
/// The application moves the windows itself when they snap, and the window
/// system answers with a move event. Following such an event would move the
/// window again, for ever, so the events that answer a move of the
/// application are left alone.
pub fn moved_by_the_user(place: (i32, i32), position: (i32, i32)) -> bool {
    (position.0 - place.0).abs() > 1 || (position.1 - place.1).abs() > 1
}

/// Remembers a candidate edge for the snapping.
///
/// The candidate is the closest one: the distance decides, and the first
/// candidate of equal distance wins. `current` is where the edge is now,
/// and `target` is where it would be if the window snapped.
fn consider_edge(
    best: &mut Option<(i32, i32, usize)>,
    current: i32,
    target: i32,
    index: usize,
    threshold: i32,
) {
    let distance = current.abs_diff(target);
    if distance > u32::try_from(threshold).unwrap_or(u32::MAX) {
        return;
    }
    let distance = i32::try_from(distance).unwrap_or(i32::MAX);
    if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
        *best = Some((distance, target, index));
    }
}

/// Where the moving window snaps to, and the window it snaps to.
///
/// The axes are independent: the window snaps in x and in y, each to the
/// closest edge of a nearby window. The original lines the edges of the
/// windows up, so that they sit flush against each other.
///
/// A window only snaps to a neighbour it is dragged against: the windows
/// have to be near each other in the other axis as well, or the window
/// would jump across the screen to line up with one that is far away.
#[must_use]
pub fn snap_target(moving: Rect, others: &[Rect], threshold: i32) -> ((i32, i32), Option<usize>) {
    if threshold <= 0 {
        return ((moving.x, moving.y), None);
    }

    // (distance, snapped value, the window the edge belongs to)
    let mut x: Option<(i32, i32, usize)> = None;
    let mut y: Option<(i32, i32, usize)> = None;

    for (index, other) in others.iter().enumerate() {
        // The windows have to be near each other: the original snaps a
        // window to the neighbour it is dragged against.
        let near_x = moving.y < other.bottom() + threshold && other.y < moving.bottom() + threshold;
        let near_y = moving.x < other.right() + threshold && other.x < moving.right() + threshold;
        if near_x {
            // The moving window stands to the right of the other one.
            consider_edge(&mut x, moving.x, other.right(), index, threshold);
            // The moving window stands to the left of the other one.
            consider_edge(&mut x, moving.x, other.x - moving.width, index, threshold);
            // The left edges line up.
            consider_edge(&mut x, moving.x, other.x, index, threshold);
            // The right edges line up.
            consider_edge(
                &mut x,
                moving.x,
                other.right() - moving.width,
                index,
                threshold,
            );
        }
        if near_y {
            // The moving window stands below the other one.
            consider_edge(&mut y, moving.y, other.bottom(), index, threshold);
            // The moving window stands above the other one.
            consider_edge(&mut y, moving.y, other.y - moving.height, index, threshold);
            // The top edges line up.
            consider_edge(&mut y, moving.y, other.y, index, threshold);
            // The bottom edges line up.
            consider_edge(
                &mut y,
                moving.y,
                other.bottom() - moving.height,
                index,
                threshold,
            );
        }
    }

    let place = (
        x.map_or(moving.x, |(_, value, _)| value),
        y.map_or(moving.y, |(_, value, _)| value),
    );
    // The window the moving window snapped to is the one with the closest
    // edge.
    let neighbour = match (x, y) {
        (Some((distance, _, index)), Some((other_distance, _, other))) => {
            if distance <= other_distance {
                Some(index)
            } else {
                Some(other)
            }
        }
        (Some((_, _, index)), None) | (None, Some((_, _, index))) => Some(index),
        (None, None) => None,
    };
    (place, neighbour)
}

/// Snaps the moving window to a nearby window edge, if any is within `threshold` pixels.
///
/// Returns the snapped position `(x, y)`. The axes snap independently, each
/// to the closest edge of a nearby window. Returns the input unchanged when
/// nothing is within the threshold.
#[must_use]
pub fn snap_position(moving: Rect, others: &[Rect], threshold: i32) -> (i32, i32) {
    snap_target(moving, others, threshold).0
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

/// How long a GPU frame may take before the software canvas takes over.
///
/// A frame that takes seconds means the presentation path is in trouble:
/// the driver is either blocked or has no image ready. The software canvas
/// is slower, but it paints.
const SLOW_FRAME: Duration = Duration::from_secs(2);

/// How long a GPU frame may take before the software canvas takes over.
///
/// The application draws all of its windows in one tick, and the pointer is
/// answered between the ticks. A frame that takes half a tick leaves no
/// room for the other windows, and a driver that is slower than the
/// software canvas only makes the application slower.
const SLOW_GPU_FRAME: Duration = Duration::from_millis(8);

/// How many GPU frames are left out of the comparison.
///
/// The first frames carry the warm-up of the driver: the first draw after
/// the pipeline was built is slower than the ones after it.
const WARMUP_FRAMES: u32 = 3;

/// How long the GPU canvas may take to come up.
///
/// The driver builds the surface, the swapchain and the pipeline when the
/// canvas is created, and it can block in any of them. The main thread
/// waits no longer than this, and then paints the window with the software
/// canvas.
const CANVAS_TIMEOUT: Duration = Duration::from_secs(10);

/// How far a window is dragged near another one before it snaps to it, in
/// physical pixels.
///
/// The original snaps the windows when they are dragged against each other.
const SNAP_THRESHOLD: i32 = 10;

/// How long the GPU path may paint nothing before the software canvas takes
/// over.
///
/// A window that is never painted is a window that is not there. The GPU
/// gets a few seconds to present a frame; after that the software canvas
/// paints the window, whatever the driver says.
const GPU_GRACE: Duration = Duration::from_secs(3);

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

/// Whether the submenu that is open stays open when the pointer rests on a
/// level.
///
/// The pointer over the border or the padding of the panel is not over an
/// entry of it, and the submenu that is open stays open: the pointer is on
/// its way to it, and it would vanish under the pointer. The pointer over
/// another entry closes it, the way the original does.
///
/// `index` is the entry under the pointer, if any, and `open` is the entry
/// whose submenu is open.
#[must_use]
fn submenu_stays_open(index: Option<usize>, open: Option<usize>) -> bool {
    match index {
        // The pointer is not over an entry of the panel.
        None => true,
        // The entry under the pointer is the one whose submenu is open.
        Some(index) => open == Some(index),
    }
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

/// The place of one window on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPlacement {
    /// Which window it is.
    pub kind: WindowKind,
    /// The left edge of the window, in physical pixels.
    pub x: i32,
    /// The top edge of the window, in physical pixels.
    pub y: i32,
}

/// The places of the windows on the screen, remembered between runs.
///
/// The host reads the places when it creates the windows and writes them
/// when the user moves one, so the windows come back where they were.
///
/// A platform that cannot place a window ignores the places: Wayland lets
/// the compositor choose where a window appears, and it does not tell the
/// application where the window is.
#[derive(Debug, Clone, Default)]
pub struct WindowPositions {
    inner: Arc<Mutex<Vec<WindowPlacement>>>,
}

impl WindowPositions {
    /// The place of the window `kind`, if it was remembered.
    #[must_use]
    pub fn get(&self, kind: WindowKind) -> Option<(i32, i32)> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|placement| placement.kind == kind)
            .map(|placement| (placement.x, placement.y))
    }

    /// Remembers the place of the window `kind`.
    pub fn set(&self, kind: WindowKind, x: i32, y: i32) {
        let mut placements = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match placements
            .iter_mut()
            .find(|placement| placement.kind == kind)
        {
            Some(placement) => {
                placement.x = x;
                placement.y = y;
            }
            None => placements.push(WindowPlacement { kind, x, y }),
        }
    }

    /// Every remembered place.
    #[must_use]
    pub fn all(&self) -> Vec<WindowPlacement> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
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

/// The place of one level of a menu tree.
///
/// The offset is measured from the menu button, in logical pixels: the root
/// of the tree starts at the button, and a submenu starts beside the entry
/// that opened it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuLevelRect {
    /// The level's top-left corner, relative to the menu button.
    pub offset: (i32, i32),
    /// The level's width and height.
    pub size: (i32, i32),
}

/// The offset of a submenu that opens beside the entry at `entry_y`.
///
/// The submenu opens to the right of its parent, with its top at the entry
/// that opened it. A submenu that would not fit on the screen opens to the
/// left of the parent instead.
#[must_use]
pub fn submenu_offset(
    parent: &MenuLevelRect,
    entry_y: i32,
    child_width: i32,
    opens_left: bool,
) -> (i32, i32) {
    let x = if opens_left {
        parent.offset.0 - child_width
    } else {
        parent.offset.0 + parent.size.0
    };
    (x, parent.offset.1 + entry_y)
}

/// Whether a submenu opens to the left of its parent.
///
/// The submenu opens to the right of the parent. It opens to the left when
/// it would not fit there and it fits on the left.
///
/// The parent and the submenu are measured in logical pixels, the screen in
/// physical ones, and `scale` is the physical pixels per logical pixel.
#[must_use]
pub fn submenu_opens_left(
    parent_left: i32,
    parent_width: i32,
    child_width: i32,
    scale: i32,
    screen_left: i32,
    screen_width: i32,
) -> bool {
    let right = parent_left + (parent_width + child_width) * scale;
    let left = parent_left - child_width * scale;
    right > screen_left + screen_width && left >= screen_left
}

/// The bounds of a menu tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuTreeBounds {
    /// The tree's top-left corner, relative to the menu button.
    pub origin: (i32, i32),
    /// The tree's width and height.
    pub size: (i32, i32),
}

/// The bounds of the open levels of a menu tree.
///
/// The origin is the smallest offset of the levels, and the size reaches
/// from there to the largest right and bottom edge. A tree without levels
/// has no bounds.
#[must_use]
pub fn menu_tree_bounds(levels: impl IntoIterator<Item = MenuLevelRect>) -> MenuTreeBounds {
    let mut left = i32::MAX;
    let mut top = i32::MAX;
    let mut right = i32::MIN;
    let mut bottom = i32::MIN;
    let mut any = false;
    for level in levels {
        any = true;
        left = left.min(level.offset.0);
        top = top.min(level.offset.1);
        right = right.max(level.offset.0 + level.size.0);
        bottom = bottom.max(level.offset.1 + level.size.1);
    }
    if !any {
        return MenuTreeBounds {
            origin: (0, 0),
            size: (0, 0),
        };
    }
    MenuTreeBounds {
        origin: (left, top),
        size: (right - left, bottom - top),
    }
}

/// What the GPU path did with a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GpuFrame {
    /// The frame reached the screen.
    Painted,
    /// The driver had no image ready, so the window was not painted.
    Skipped,
    /// The canvas of the window is still being built.
    ///
    /// The driver can block in the surface, the swapchain or the shader,
    /// and the main thread must not wait for it: the pointer would not be
    /// answered while the driver builds. The window is painted with the
    /// software canvas until the canvas is ready.
    Pending,
    /// The GPU path cannot be used.
    Failed,
}

/// The GPU canvas of a window that the driver is still building.
struct PendingCanvas {
    /// The channel the worker sends the canvas through.
    receiver: std::sync::mpsc::Receiver<Result<GpuCanvas, UiError>>,
    /// When the build started.
    started: Instant,
}

/// What the application does about the GPU path after a frame.
///
/// The result is the new average of the frame times and whether the GPU
/// path has to give way to the software canvas.
///
/// The first frames carry the warm-up of the driver and are left out: the
/// first draw after the pipeline was built is slower than the ones after
/// it, and it says nothing about the frames that follow.
pub fn gpu_path_verdict(average: Duration, frames: u32, elapsed: Duration) -> (Duration, bool) {
    let frames = frames.saturating_add(1);
    if frames <= WARMUP_FRAMES {
        return (average, false);
    }
    let average = if frames == WARMUP_FRAMES + 1 {
        elapsed
    } else {
        (average + elapsed) / 2
    };
    (average, average > SLOW_GPU_FRAME)
}

/// A physical position as whole pixels.
///
/// The pointer's position is a physical offset with a fraction, and the
/// menus are laid out in whole pixels.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn physical_pixel(value: f64) -> i32 {
    value.round() as i32
}

/// Whether the menu is open.
///
/// The state is a type of its own, so a press on the menu button cannot
/// ask the wrong question about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuOpenState {
    /// The menu shows its tree.
    Open,
    /// There is no menu.
    Closed,
}

impl MenuOpenState {
    /// Whether a press on the menu button opens the menu.
    ///
    /// The button closes an open menu and opens a closed one.
    #[must_use]
    pub fn opens_on_press(self) -> bool {
        self == Self::Closed
    }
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
#[derive(Debug, Clone)]
pub struct HostOptions {
    /// Integer scale factor applied to every window.
    pub scale: u32,
    /// Which canvas backend the windows use.
    pub backend: BackendChoice,
    /// Whether the windows stay above other applications.
    pub always_on_top: bool,
    /// The skin to load at startup, if any.
    pub skin: Option<SkinSource>,
    /// Directory scanned for skins when cycling with Ctrl+Shift+S.
    pub skins_dir: Option<PathBuf>,
    /// Where the windows were the last time the application closed.
    ///
    /// The host puts the windows back where they were and writes their
    /// places when the user moves one.
    pub window_positions: WindowPositions,
}

impl Default for HostOptions {
    fn default() -> Self {
        Self {
            scale: 1,
            backend: BackendChoice::default(),
            always_on_top: false,
            skin: None,
            skins_dir: None,
            window_positions: WindowPositions::default(),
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
    // The watchdog says whether the application is stuck or idle, which is
    // the difference between a frozen window and a window that is not
    // painted.
    crate::diagnostics::start_watchdog();
    let event_loop = EventLoop::new().map_err(|err| UiError::Host(err.to_string()))?;
    let initial_skin = options.skin.clone();
    let choice = options.backend;
    let mut host = Host::new(app, options);
    // The software backend does not touch the GPU at all: no driver is
    // asked anything, so nothing can block in one.
    let context = if choice == BackendChoice::Software {
        None
    } else {
        GpuContext::try_acquire(event_loop.owned_display_handle(), choice.backends())
    };
    host.backend = choose_backend(choice, context.is_some());
    if context.is_some() {
        host.gpu_context = context;
        host.gpu_grace = Instant::now();
    }
    if choice == BackendChoice::Gpu && host.gpu_context.is_none() {
        tracing::warn!("the GPU was asked for, but no device is available");
    }
    tracing::info!(backend = ?host.backend, "the window backend");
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

/// One open level of the menu tree.
#[derive(Clone)]
struct MenuLevel {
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
    /// The level's offset from the menu button, in logical pixels.
    ///
    /// The offset is negative when the level opens to the left of its
    /// parent, which happens when the submenu would not fit on the screen.
    offset: (i32, i32),
}

/// One level of the menu tree, ready to be drawn.
struct DrawnLevel {
    /// The items of the level.
    items: Vec<MenuItem>,
    /// The layout of the level.
    layout: MenuLayout,
    /// The highlighted item of the level.
    hovered: Option<usize>,
    /// The level's place in the window, in logical pixels.
    at: (i32, i32),
}

/// The open menu: one window that shows every level of the tree.
///
/// The levels are drawn into one window instead of one window per level.
/// A platform that cannot place a window would otherwise pile every level
/// on top of the others, and the menu would be unusable.
struct MenuPopup {
    /// The popup's window.
    window: Window,
    /// The popup's surface.
    surface: Surface<OwnedDisplayHandle, OwnedWindowHandle>,
    /// The open levels, the root first.
    levels: Vec<MenuLevel>,
    /// The menu button's place on the screen, in physical pixels.
    ///
    /// The root of the tree starts there, so the tree's own origin is
    /// measured from it.
    button: (i32, i32),
    /// The tree's origin, in logical pixels from the menu button.
    ///
    /// The window starts there, so the level with this offset sits at the
    /// window's top-left corner.
    origin: (i32, i32),
    /// The tree's size, in logical pixels.
    size: (i32, i32),
    /// The rectangle of every level within the window, in physical pixels.
    rects: Vec<MenuPopupRect>,
    /// The size the window was last asked for, in physical pixels.
    requested: (u32, u32),
    /// The size the window had when it was last looked at.
    observed: (u32, u32),
    /// The window's place on the screen, in physical pixels.
    position: (i32, i32),
    /// The pointer's last place in the popup, in physical pixels.
    pointer: Option<(i32, i32)>,
}

impl MenuPopup {
    /// Recomputes the tree's geometry after the levels changed.
    ///
    /// The levels are drawn into one window, so the window's size and the
    /// place of every level within it follow the tree.
    fn refresh_geometry(&mut self, scale: i32) {
        let bounds = menu_tree_bounds(self.levels.iter().map(|level| MenuLevelRect {
            offset: level.offset,
            size: (level.layout.width, level.layout.height),
        }));
        self.origin = bounds.origin;
        self.size = bounds.size;
        self.rects = self
            .levels
            .iter()
            .map(|level| {
                let offset = (
                    level.offset.0 - bounds.origin.0,
                    level.offset.1 - bounds.origin.1,
                );
                MenuPopupRect {
                    x: offset.0 * scale,
                    y: offset.1 * scale,
                    width: level.layout.width * scale,
                    height: level.layout.height * scale,
                }
            })
            .collect();
    }

    /// Asks the window for the size the tree needs.
    ///
    /// The window has no decorations and the user cannot resize it, but the
    /// tree grows when a submenu opens. The size hints tell the window
    /// manager that the window is exactly this big.
    fn request_size(&mut self, physical: (u32, u32), logical: (u32, u32)) {
        self.requested = physical;
        self.window
            .set_min_inner_size(Some(winit::dpi::LogicalSize::new(logical.0, logical.1)));
        self.window
            .set_max_inner_size(Some(winit::dpi::LogicalSize::new(logical.0, logical.1)));
        let _ = self
            .window
            .request_inner_size(winit::dpi::PhysicalSize::new(physical.0, physical.1));
    }
}

/// Per-window state owned by the host.
struct WindowState {
    kind: WindowKind,
    /// The window, shared with the GPU canvas that presents to it.
    window: Arc<Window>,
    surface: Surface<OwnedDisplayHandle, OwnedWindowHandle>,
    /// The GPU canvas of this window.
    ///
    /// It is created with the first GPU frame and kept for the rest of the
    /// window's life: a canvas per frame means a surface, a swapchain and a
    /// pipeline per frame, which is what wedged the presentation path.
    gpu: Option<GpuCanvas>,
    /// The GPU canvas of this window that is still being built.
    ///
    /// The driver builds the canvas on a worker thread, because it can
    /// block in the surface, the swapchain or the shader. The window is
    /// painted with the software canvas until the canvas arrives, so that
    /// the driver never keeps the application from answering the pointer.
    pending_gpu: Option<PendingCanvas>,
    shaded: bool,
    /// Whether the window has painted a frame.
    ///
    /// The first frame of a window is worth a line of the log: it says the
    /// window reached the screen.
    painted: bool,
    /// Where the window is, in physical pixels.
    ///
    /// The application keeps the places itself: a platform that does not
    /// report where a window is (Wayland) would leave the snapping and the
    /// groups without a place to work with.
    place: (i32, i32),
    /// The group of windows this one moves with.
    ///
    /// The original keeps the windows that were snapped together together:
    /// dragging one of them moves the others.
    group: usize,
}

// The switches are unrelated: the window level, the zoom and the easy move.
// Grouping them into a struct of flags would hide which switch a flag
// belongs to.
struct Host {
    app: UiApp,
    options: HostOptions,
    /// The open menu, with all of its levels.
    menu: Option<MenuPopup>,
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
    /// When the GPU path started.
    ///
    /// The software canvas takes over when the GPU has had this long and
    /// has painted nothing.
    gpu_grace: Instant,
    /// The number of groups of windows that have been formed.
    ///
    /// The windows that were snapped together share a group and move with
    /// each other, the way they do in the original.
    groups: usize,
    /// The time the GPU frames took, on average.
    ///
    /// The application draws its windows in one tick and answers the
    /// pointer between the ticks. A GPU path that is slower than the tick
    /// keeps the pointer waiting, and the software canvas takes over.
    gpu_frame_time: Duration,
    /// The number of GPU frames that were drawn.
    gpu_frames: u32,
}

impl Host {
    fn new(app: UiApp, options: HostOptions) -> Self {
        let always_on_top = options.always_on_top;
        Self {
            app,
            options,
            menu: None,
            always_on_top,
            double_size: false,
            easy_move: false,
            display_scale: 1,
            context: None,
            windows: Vec::new(),
            drag: None,
            last_title_click: None,
            last_row_click: None,
            cursor: HashMap::new(),
            last_tick: None,
            modifiers: ModifiersState::empty(),
            focused: None,
            focus_outside_menu: 0,
            pressed: None,
            gpu_context: None,
            backend: Backend::Software,
            current_skin_path: None,
            gpu_grace: Instant::now(),
            groups: 0,
            gpu_frame_time: Duration::ZERO,
            gpu_frames: 0,
        }
    }

    /// The number of a new group of windows.
    fn next_group(&mut self) -> usize {
        self.groups += 1;
        self.groups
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

    /// Closes the open menu.
    fn close_menu(&mut self) {
        self.menu = None;
        self.focus_outside_menu = 0;
    }

    /// Drops the popup of `window_id`, if it is one.
    ///
    /// A popup the window manager closed must not stay open, or the menu
    /// would keep a level whose window is gone.
    fn drop_popup(&mut self, window_id: WindowId) {
        self.cursor.remove(&window_id);
        if self.is_menu_window(window_id) {
            self.close_menu();
        }
    }

    /// Whether the window `window_id` shows the menu.
    fn is_menu_window(&self, window_id: WindowId) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|popup| popup.window.id() == window_id)
    }

    /// Whether the menu is open.
    fn menu_state(&self) -> MenuOpenState {
        if self.menu.is_some() {
            MenuOpenState::Open
        } else {
            MenuOpenState::Closed
        }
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
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1).max(1);
        // The menu opens under the button it belongs to. Wayland does not
        // report where the window is, so the button's place on the screen
        // falls back to the monitor's origin.
        let origin = state
            .window
            .outer_position()
            .ok()
            .map(|position| (position.x, position.y));
        let button = menu_button_position(
            origin,
            self.screen_rect().0,
            (tree.x() * scale, tree.y() * scale),
        );
        let layout = layout_menu(&items, &MenuMetrics::default());
        let level = MenuLevel {
            items,
            path: Vec::new(),
            hovered: None,
            pending: None,
            layout,
            // The root of the tree starts at the button.
            offset: (0, 0),
        };
        self.create_menu_popup(event_loop, level, button);
    }

    /// Opens the submenu of the item at `index` of the level `level`.
    fn open_submenu(&mut self, level: usize, index: usize) {
        // The submenu opens now: nothing waits for it any more.
        self.cancel_pending_submenu(level);
        let Some((items, parent, entry_y)) = self.menu.as_ref().and_then(|popup| {
            let parent = popup.levels.get(level)?;
            let MenuItem::Submenu { items, .. } = parent.items.get(index)? else {
                return None;
            };
            Some((items.clone(), parent.clone(), parent.layout.items[index].y))
        }) else {
            return;
        };
        let layout = layout_menu(&items, &MenuMetrics::default());
        let mut path = parent.path.clone();
        path.push(index);
        // The submenu opens beside the entry that opened it.
        let offset = self.submenu_offset(&parent, entry_y, layout.width);
        let Some(popup) = self.menu.as_mut() else {
            return;
        };
        // A parent has one submenu at a time, so the level that is open is
        // closed before the new one is built.
        popup.levels.truncate(level + 1);
        popup.levels.push(MenuLevel {
            items,
            path,
            hovered: None,
            pending: None,
            layout,
            offset,
        });
        // The tree grew, so the window grows with it.
        self.sync_menu_window();
    }

    /// The offset of a submenu that opens beside the entry at `entry_y`.
    ///
    /// The submenu opens to the right of its parent. It opens to the left
    /// when it would not fit on the screen there.
    fn submenu_offset(&self, parent: &MenuLevel, entry_y: i32, child_width: i32) -> (i32, i32) {
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1).max(1);
        let (screen_origin, screen) = self.screen_rect();
        let Some(popup) = self.menu.as_ref() else {
            return (0, 0);
        };
        let parent_left = popup.button.0 + parent.offset.0 * scale;
        let opens_left = submenu_opens_left(
            parent_left,
            parent.layout.width,
            child_width,
            scale,
            screen_origin.0,
            screen.0,
        );
        submenu_offset(
            &MenuLevelRect {
                offset: parent.offset,
                size: (parent.layout.width, parent.layout.height),
            },
            entry_y,
            child_width,
            opens_left,
        )
    }

    /// Creates the window of the menu tree.
    ///
    /// Every level of the tree is drawn into this one window. A platform
    /// that cannot place a window would otherwise pile the levels on top of
    /// the others, and the menu would be unusable.
    fn create_menu_popup(
        &mut self,
        event_loop: &ActiveEventLoop,
        level: MenuLevel,
        button: (i32, i32),
    ) {
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1).max(1);
        let size = (
            u32::try_from((level.layout.width * scale).max(1)).unwrap_or(1),
            u32::try_from((level.layout.height * scale).max(1)).unwrap_or(1),
        );
        // The popup stays on the monitor the main window is on, so the
        // clamp uses the monitor's own rectangle, not the desktop's.
        let (origin, screen) = self.screen_rect();
        let (x, y) = menu_popup_position(
            (button.0 - origin.0, button.1 - origin.1),
            (
                i32::try_from(size.0).unwrap_or(0),
                i32::try_from(size.1).unwrap_or(0),
            ),
            screen,
        );
        let (x, y) = (x + origin.0, y + origin.1);

        let attributes = Window::default_attributes()
            .with_title("rustamp")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(winit::dpi::PhysicalSize::new(size.0, size.1))
            .with_position(winit::dpi::PhysicalPosition::new(x, y))
            .with_window_level(if self.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            })
            // The popup takes the key focus, so the keyboard drives the
            // menu. Not every window manager gives a new window the focus,
            // and the menu works without it.
            .with_active(true);

        let Ok(window) = event_loop.create_window(attributes) else {
            tracing::warn!("the menu popup window could not be created");
            return;
        };
        window.focus_window();
        let Some(surface) = self.popup_surface(&window) else {
            // A popup without a surface cannot be drawn, and an empty window
            // on the screen is worse than no menu at all.
            tracing::warn!("the menu popup has no surface");
            window.set_visible(false);
            return;
        };

        let mut popup = MenuPopup {
            window,
            surface,
            levels: vec![level],
            button,
            origin: (0, 0),
            size: (0, 0),
            rects: Vec::new(),
            requested: size,
            observed: size,
            position: (x, y),
            pointer: None,
        };
        popup.refresh_geometry(scale);
        tracing::debug!(window = ?popup.window.id(), "the menu popup is created");
        self.menu = Some(popup);
        // The popup may take the focus from the window that opened the menu,
        // so the wait for that starts over.
        self.focus_outside_menu = 0;
    }

    /// Puts the popup window where the tree belongs and makes it big enough.
    ///
    /// The tree grows to the side when a submenu opens, so the window is
    /// resized with it. A platform that cannot place a window keeps it
    /// where the compositor put it.
    fn sync_menu_window(&mut self) {
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1).max(1);
        let layout_scale = i32::try_from(self.layout_scale()).unwrap_or(1).max(1);
        let (screen_origin, screen) = self.screen_rect();
        let Some(popup) = self.menu.as_mut() else {
            return;
        };
        popup.refresh_geometry(scale);
        let size = (
            u32::try_from((popup.size.0 * scale).max(1)).unwrap_or(1),
            u32::try_from((popup.size.1 * scale).max(1)).unwrap_or(1),
        );
        let logical = (
            u32::try_from((popup.size.0 * layout_scale).max(1)).unwrap_or(1),
            u32::try_from((popup.size.1 * layout_scale).max(1)).unwrap_or(1),
        );
        let actual = popup.window.inner_size();
        let actual = (actual.width, actual.height);
        if size != popup.requested {
            // The tree changed size: the window is asked for the new one.
            popup.request_size(size, logical);
        } else if actual != size && actual != popup.observed {
            // The window changed size and does not match the tree, so the
            // compositor applied a size of its own: the tree's size is asked
            // for again.
            popup.request_size(size, logical);
        }
        popup.observed = actual;
        // The window's place follows the tree: a submenu that opens to the
        // left of the button moves the window with it.
        let wanted = (
            popup.button.0 + popup.origin.0 * scale,
            popup.button.1 + popup.origin.1 * scale,
        );
        let (x, y) = menu_popup_position(
            (wanted.0 - screen_origin.0, wanted.1 - screen_origin.1),
            (
                i32::try_from(size.0).unwrap_or(0),
                i32::try_from(size.1).unwrap_or(0),
            ),
            screen,
        );
        let (x, y) = (x + screen_origin.0, y + screen_origin.1);
        if (x, y) != popup.position {
            popup.position = (x, y);
            popup
                .window
                .set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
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

        let mut states = Vec::new();
        for (kind, rect) in rects {
            states.push(self.make_window(event_loop, kind, rect)?);
        }
        self.windows = states;
        Ok(())
    }

    /// Creates one window of `kind` at `rect`, with its surface.
    ///
    /// The window comes back where it was moved to the last time, or at
    /// the place the layout gives it.
    fn make_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        kind: WindowKind,
        rect: Rect,
    ) -> Result<WindowState, UiError> {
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

        // The display's scale factor turns logical sizes into the physical
        // pixels the window actually needs; without it a HiDPI display
        // shows every window at a fraction of its intended size.
        self.display_scale = display_scale_for(window.scale_factor());
        let physical = self.display_scale;
        let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(
            u32::try_from(rect.width.max(1)).unwrap_or(1) * physical,
            u32::try_from(rect.height.max(1)).unwrap_or(1) * physical,
        ));
        // A window that was moved the last time comes back where it was;
        // the others take the place the layout gives them.
        let (x, y) = self.options.window_positions.get(kind).unwrap_or((
            rect.x * i32::try_from(physical).unwrap_or(1),
            rect.y * i32::try_from(physical).unwrap_or(1),
        ));
        window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));

        // The popups draw through the same context as the windows.
        if self.context.is_none() {
            let display_handle = OwnedDisplayHandle(
                window
                    .display_handle()
                    .map_err(|err| UiError::Host(format!("cannot read display handle: {err}")))?
                    .as_raw(),
            );
            let context = Context::new(display_handle)
                .map_err(|err| UiError::Host(format!("cannot create softbuffer context: {err}")))?;
            self.context = Some(context);
        }
        let window_handle = OwnedWindowHandle(
            window
                .window_handle()
                .map_err(|err| UiError::Host(format!("cannot read window handle: {err}")))?
                .as_raw(),
        );
        let mut surface = Surface::new(self.context.as_ref().expect("context"), window_handle)
            .map_err(|err| UiError::Host(format!("cannot create surface: {err}")))?;

        let size = window.inner_size();
        if let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        {
            surface
                .resize(width, height)
                .map_err(|err| UiError::Host(format!("cannot resize surface: {err}")))?;
        }

        tracing::info!(
            window = kind.title(),
            width = size.width,
            height = size.height,
            "the window is created"
        );
        Ok(WindowState {
            kind,
            window: Arc::new(window),
            surface,
            gpu: None,
            pending_gpu: None,
            shaded: false,
            painted: false,
            place: (x, y),
            group: self.next_group(),
        })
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
        if self.backend == Backend::Gpu {
            let started = Instant::now();
            let frame = self.draw_window_gpu(window_id, kind, scale, width, height);
            let elapsed = started.elapsed();
            if elapsed > SLOW_FRAME {
                // A frame that takes this long means the presentation path
                // is in trouble: the driver is blocked, and the pointer is
                // not answered while it is. The software canvas takes over.
                tracing::warn!(
                    window = kind.title(),
                    ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
                    "the GPU frame was slow; falling back to software"
                );
                self.backend = Backend::Software;
            }
            match frame {
                GpuFrame::Painted => {
                    self.note_frame(index);
                    self.note_gpu_frame(elapsed);
                    return;
                }
                GpuFrame::Pending => {
                    // The driver is still building the canvas: the window is
                    // painted with the software canvas, and the GPU path is
                    // not given up on.
                }
                GpuFrame::Skipped => {
                    // The driver had no image, and the wait for one took the
                    // frame's time. The pointer waited too, so the frame
                    // counts against the GPU path.
                    self.note_gpu_frame(elapsed);
                    // The driver had no image. A window that is not painted
                    // is a window that is not there, so the software canvas
                    // takes over once the GPU has had its chance.
                    if !self.windows[index].painted && self.gpu_grace.elapsed() > GPU_GRACE {
                        tracing::warn!(
                            window = kind.title(),
                            "the GPU painted nothing; falling back to software"
                        );
                        self.backend = Backend::Software;
                    }
                }
                GpuFrame::Failed => {
                    self.backend = Backend::Software;
                    tracing::warn!("GPU rendering failed; falling back to software");
                }
            }
        }

        let mut canvas = SoftwareCanvas::new(width.get(), height.get());
        self.note_open_windows();
        let model = self.app.model();
        let shaded = self.windows[index].shaded;
        // The main window keeps the highlight while its menu is open, the way
        // the original keeps the owner of a popup highlighted.
        let active =
            self.focused == Some(window_id) || (kind == WindowKind::Main && self.menu.is_some());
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
        self.note_frame(index);
    }

    /// Records that a window painted a frame.
    ///
    /// The first frame of a window is worth a line of the log: it says the
    /// window reached the screen.
    fn note_frame(&mut self, index: usize) {
        if self.windows[index].painted {
            crate::diagnostics::frame();
            return;
        }
        self.windows[index].painted = true;
        let kind = self.windows[index].kind;
        crate::diagnostics::frame();
        tracing::info!(window = kind.title(), "the window painted its first frame");
    }

    /// Starts the build of the GPU canvas of a window.
    ///
    /// The driver can block in the surface creation, in the swapchain or in
    /// the shader, and the main thread cannot wait for it: the pointer
    /// would not be answered while the driver builds. The canvas is
    /// therefore built on a worker thread, and the window is painted with
    /// the software canvas until the canvas arrives.
    fn start_gpu_canvas(&mut self, index: usize, size: (u32, u32)) -> Result<(), UiError> {
        let Some(context) = self.gpu_context.clone() else {
            return Err(UiError::Host("there is no GPU context".to_owned()));
        };
        let window = Arc::clone(&self.windows[index].window);
        // The surface is created here, on the main thread: some platforms
        // only hand out the window handle there.
        let surface = context.surface(&window)?;
        let (sender, receiver) = std::sync::mpsc::channel();
        let started = std::thread::Builder::new()
            .name("rustamp-gpu-init".to_owned())
            .spawn(move || {
                let _ = sender.send(GpuCanvas::new(window, surface, &context, size));
            });
        if started.is_err() {
            return Err(UiError::Host("cannot start the GPU thread".to_owned()));
        }
        tracing::info!("the GPU canvas is being created");
        self.windows[index].pending_gpu = Some(PendingCanvas {
            receiver,
            started: Instant::now(),
        });
        Ok(())
    }

    /// Records the time a GPU frame took.
    ///
    /// The application draws all of its windows in one tick and answers the
    /// pointer between the ticks. A GPU path that is slower than the tick
    /// keeps the pointer waiting, so the software canvas takes over: it is
    /// slower than a real GPU, but it never keeps the pointer waiting.
    fn note_gpu_frame(&mut self, elapsed: Duration) {
        let (average, too_slow) = gpu_path_verdict(self.gpu_frame_time, self.gpu_frames, elapsed);
        self.gpu_frame_time = average;
        self.gpu_frames += 1;
        if too_slow {
            self.backend = Backend::Software;
            tracing::warn!(
                ms = u64::try_from(average.as_millis()).unwrap_or(u64::MAX),
                "the GPU path is too slow for the pointer; falling back to software"
            );
        }
    }

    /// Takes the GPU canvas of a window, if the driver has finished it.
    ///
    /// The window is painted with the software canvas while the canvas is
    /// not there, and the GPU path is given up on when the driver takes
    /// longer than it should. The result says whether the canvas is ready.
    fn take_gpu_canvas(&mut self, index: usize) -> Option<Result<GpuCanvas, UiError>> {
        let pending = self.windows[index].pending_gpu.take()?;
        match pending.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if pending.started.elapsed() > CANVAS_TIMEOUT {
                    tracing::warn!(
                        seconds = CANVAS_TIMEOUT.as_secs(),
                        "the GPU canvas did not come up in time; falling back to software"
                    );
                    return Some(Err(UiError::Host(
                        "the GPU canvas did not come up in time".to_owned(),
                    )));
                }
                self.windows[index].pending_gpu = Some(pending);
                None
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Some(Err(UiError::Host("the GPU thread ended".to_owned())))
            }
        }
    }

    /// Renders `window_id` through a [`GpuCanvas`] for this frame. Returns
    /// `false` when the GPU path cannot be used, so the caller falls back
    /// to the software canvas.
    ///
    /// The canvas of a window is created with its first GPU frame and kept
    /// for the rest of the window's life. A canvas per frame means a
    /// surface, a swapchain and a pipeline per frame, and that churn is
    /// what wedged the presentation path.
    fn draw_window_gpu(
        &mut self,
        window_id: WindowId,
        kind: WindowKind,
        scale: u32,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> GpuFrame {
        if self.gpu_context.is_none() {
            return GpuFrame::Failed;
        }
        let Some(index) = self
            .windows
            .iter()
            .position(|state| state.window.id() == window_id)
        else {
            return GpuFrame::Failed;
        };
        if self.windows[index].gpu.is_none() {
            // The canvas is built on a worker thread: the window is painted
            // with the software canvas until it arrives.
            if self.windows[index].pending_gpu.is_none()
                && let Err(err) = self.start_gpu_canvas(index, (width.get(), height.get()))
            {
                tracing::warn!("cannot start the GPU canvas: {err}");
                return GpuFrame::Failed;
            }
            match self.take_gpu_canvas(index) {
                Some(Ok(canvas)) => {
                    tracing::info!("the GPU canvas is ready");
                    self.windows[index].gpu = Some(canvas);
                }
                Some(Err(err)) => {
                    tracing::warn!("the GPU canvas failed: {err}");
                    return GpuFrame::Failed;
                }
                None => return GpuFrame::Pending,
            }
        }
        let shaded = self.windows[index].shaded;
        let Some(canvas) = self.windows[index].gpu.as_mut() else {
            return GpuFrame::Failed;
        };
        // A resize reconfigures the surface; an unchanged size does nothing.
        if let Err(err) = canvas.resize((width.get(), height.get())) {
            tracing::warn!("cannot resize the GPU canvas: {err}");
            return GpuFrame::Failed;
        }
        let model = self.app.model();
        let skin = self.app.active_skin();
        // The main window keeps the highlight while its menu is open, the way
        // the original keeps the owner of a popup highlighted.
        let active =
            self.focused == Some(window_id) || (kind == WindowKind::Main && self.menu.is_some());
        match kind {
            WindowKind::Main => {
                if shaded {
                    render_main_shaded(canvas, model, &skin, scale, active, self.pressed);
                } else {
                    render_main(canvas, model, &skin, scale, active, false, self.pressed);
                }
            }
            WindowKind::Equalizer => render_equalizer(canvas, model, &skin, scale, shaded),
            WindowKind::Playlist => render_playlist(canvas, model, &skin, scale, shaded),
            WindowKind::Visualization => {
                let vis = self.app.render_vis_plugin(&model.spectrum);
                render_visualization(canvas, model, &skin, scale, vis.as_ref(), shaded);
            }
        }
        // A skipped frame is not a failure: the GPU is still usable.
        match canvas.render() {
            Ok(true) => GpuFrame::Painted,
            Ok(false) => GpuFrame::Skipped,
            Err(err) => {
                tracing::warn!("the GPU frame failed: {err}");
                GpuFrame::Failed
            }
        }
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
            tracing::debug!(
                window = ?window_id,
                "the pointer pressed, but the pointer was never seen"
            );
            return;
        };

        let target = self.hit_test(window_id, position);
        tracing::debug!(
            window = ?window_id,
            x = position.0,
            y = position.1,
            target = ?target,
            "the pointer pressed"
        );
        let Some(target) = target else {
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

        // The EQ and playlist toggles take their window away or bring it
        // back.
        if matches!(target, HitTarget::EqualizerToggle) {
            self.toggle_window_visible(event_loop, WindowKind::Equalizer);
            return;
        }
        if matches!(target, HitTarget::PlaylistToggle) {
            self.toggle_window_visible(event_loop, WindowKind::Playlist);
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
            HostCommand::ToggleWindow(kind) => self.toggle_window_visible(event_loop, kind),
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
                if self.menu_state().opens_on_press() {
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
    /// windows' close buttons take them away, and the main window's toggles
    /// bring them back.
    ///
    /// The window is destroyed, not hidden: on Wayland the compositor owns
    /// the geometry and `set_visible` does nothing, so hiding a window
    /// would leave it on the screen.
    fn close_window(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId) {
        let Some(kind) = self
            .windows
            .iter()
            .find(|state| state.window.id() == window_id)
            .map(|state| state.kind)
        else {
            return;
        };
        if kind == WindowKind::Main {
            event_loop.exit();
            return;
        }
        self.destroy_window(kind);
    }

    /// Says which of the child windows are open.
    ///
    /// The main window lights the equalizer and playlist buttons while
    /// their windows are open, the way the original lights them.
    fn note_open_windows(&mut self) {
        self.app.set_open_windows(
            self.windows
                .iter()
                .any(|state| state.kind == WindowKind::Equalizer),
            self.windows
                .iter()
                .any(|state| state.kind == WindowKind::Playlist),
        );
    }

    /// Destroys the window of `kind`, so that it is not there.
    ///
    /// The window's state goes with it: the surface, the GPU canvas and
    /// the place the application kept for it. The window comes back, where
    /// it was moved to, when its toggle is pressed again.
    fn destroy_window(&mut self, kind: WindowKind) {
        let Some(index) = self.windows.iter().position(|state| state.kind == kind) else {
            return;
        };
        let id = self.windows[index].window.id();
        self.windows.remove(index);
        self.cursor.remove(&id);
        if self.focused == Some(id) {
            self.focused = None;
        }
        if self.drag.is_some_and(|(drag_id, _)| drag_id == id) {
            self.drag = None;
        }
        if self
            .last_row_click
            .is_some_and(|(row_id, _, _)| row_id == id)
        {
            self.last_row_click = None;
        }
    }

    /// The level under the pointer, and the pointer's place in it.
    ///
    /// Every level is drawn into one window, so the pointer's place in the
    /// window says which level it is over. The place is in the level's own
    /// pixels.
    fn menu_level_at(&self, point: (i32, i32)) -> Option<(usize, i32, i32)> {
        let popup = self.menu.as_ref()?;
        let scale = i32::try_from(self.logical_scale()).unwrap_or(1).max(1);
        let level = popup_target(&popup.rects, point)?;
        let rect = popup.rects[level];
        Some((
            level,
            (point.0 - rect.x) / scale,
            (point.1 - rect.y) / scale,
        ))
    }

    /// Handles the pointer moving over the menu.
    fn handle_menu_hover(&mut self, point: (i32, i32)) {
        let Some((level, x, y)) = self.menu_level_at(point) else {
            // The pointer is not over the menu, so nothing waits for it.
            self.cancel_pending_submenus();
            return;
        };
        // The entry under the pointer, the submenu it opens and the submenu
        // that is open already.
        let (index, submenu, open) = {
            let Some(popup) = self.menu.as_ref() else {
                return;
            };
            let Some(level_data) = popup.levels.get(level) else {
                return;
            };
            let index = hit_test_menu(&level_data.layout, x, y);
            let submenu = index.and_then(|index| match &level_data.items[index] {
                MenuItem::Submenu { .. } => Some(index),
                _ => None,
            });
            let open = popup
                .levels
                .get(level + 1)
                .and_then(|child| child.path.last().copied());
            (index, submenu, open)
        };
        if let Some(index) = index
            && let Some(popup) = self.menu.as_mut()
            && let Some(level_data) = popup.levels.get_mut(level)
        {
            level_data.hovered = Some(index);
        }
        if submenu_stays_open(index, open) {
            // The pointer is over the entry whose submenu is open, or over
            // the border or the padding of the panel: the submenu that is
            // open stays open, and nothing waits for it.
            self.arm_pending_submenu(level, None);
            return;
        }
        // The pointer left the deeper levels.
        let deeper = self
            .menu
            .as_ref()
            .is_some_and(|popup| popup.levels.len() > level + 1);
        if let Some(popup) = self.menu.as_mut() {
            popup.levels.truncate(level + 1);
        }
        if deeper {
            // The tree shrank, so the window shrinks with it.
            self.sync_menu_window();
        }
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
        let Some(popup) = self.menu.as_mut() else {
            return;
        };
        for (other, level_data) in popup.levels.iter_mut().enumerate() {
            level_data.pending = if other == level {
                pending_submenu(level_data.pending, index, now)
            } else {
                None
            };
        }
    }

    /// Cancels the submenu that waits for the pointer to rest on an entry.
    fn cancel_pending_submenu(&mut self, level: usize) {
        if let Some(popup) = self.menu.as_mut()
            && let Some(level_data) = popup.levels.get_mut(level)
        {
            level_data.pending = None;
        }
    }

    /// Cancels every submenu that waits for the pointer.
    ///
    /// The keyboard and the mouse take turns at the menu, so a wait that the
    /// pointer started does not survive either of them.
    fn cancel_pending_submenus(&mut self) {
        if let Some(popup) = self.menu.as_mut() {
            for level_data in &mut popup.levels {
                level_data.pending = None;
            }
        }
    }

    /// Handles the pointer leaving the menu.
    ///
    /// A submenu that waits for the pointer must not open once the pointer
    /// is gone.
    fn handle_cursor_left(&mut self, window_id: WindowId) {
        if self.is_menu_window(window_id) {
            self.cancel_pending_submenus();
        }
    }

    /// Opens the submenu under the pointer, once the pointer has rested on it.
    ///
    /// Returns the time the next waiting submenu is due.
    fn open_pending_submenu(&mut self, now: Instant) -> Option<Instant> {
        let due = self.menu.as_ref().and_then(|popup| {
            popup
                .levels
                .iter()
                .enumerate()
                .find_map(|(level, level_data)| {
                    let pending = level_data.pending?;
                    submenu_hover_elapsed(&pending, now).then_some((level, pending.index))
                })
        });
        if let Some((level, index)) = due {
            self.open_submenu(level, index);
        }
        self.menu.as_ref().and_then(|popup| {
            popup
                .levels
                .iter()
                .filter_map(|level_data| level_data.pending)
                .map(|pending| pending_deadline(&pending))
                .min()
        })
    }

    /// Handles a click in the menu.
    fn handle_menu_click(&mut self, event_loop: &ActiveEventLoop, point: (i32, i32)) {
        let Some((level, x, y)) = self.menu_level_at(point) else {
            return;
        };
        let Some(popup) = self.menu.as_ref() else {
            return;
        };
        let Some(level_data) = popup.levels.get(level) else {
            return;
        };
        let Some(index) = hit_test_menu(&level_data.layout, x, y) else {
            return;
        };
        let Some(item) = level_data.items.get(index).cloned() else {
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
            MenuItem::Submenu { .. } => self.open_submenu(level, index),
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
        let Some(popup) = self.menu.as_ref() else {
            return;
        };
        let Some(level_data) = popup.levels.get(level) else {
            return;
        };
        let Some(index) = level_data.hovered else {
            return;
        };
        let Some(item) = level_data.items.get(index).cloned() else {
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
            MenuItem::Submenu { .. } => self.open_submenu(level, index),
        }
    }

    /// Moves the highlight of a menu level to the next entry.
    fn move_highlight(&mut self, level: usize, delta: i32) {
        let Some(popup) = self.menu.as_ref() else {
            return;
        };
        let Some(level_data) = popup.levels.get(level) else {
            return;
        };
        let count = i64::try_from(level_data.items.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        // Nothing is highlighted yet: the first step lands on the first entry,
        // or on the last one when the highlight moves up.
        let start = level_data
            .hovered
            .map_or(if delta > 0 { -1_i64 } else { 0_i64 }, |index| {
                i64::try_from(index).unwrap_or(0)
            });
        let mut index = start;
        for _ in 0..count {
            index = (index + i64::from(delta)).rem_euclid(count);
            let Some(item) = level_data.items.get(usize::try_from(index).unwrap_or(0)) else {
                continue;
            };
            if matches!(item, MenuItem::Separator) {
                continue;
            }
            if let Some(popup) = self.menu.as_mut()
                && let Some(level_data) = popup.levels.get_mut(level)
            {
                level_data.hovered = Some(usize::try_from(index).unwrap_or(0));
            }
            // The keyboard drives the menu now, so the pointer no longer
            // waits for a submenu to open.
            self.cancel_pending_submenus();
            return;
        }
    }

    /// Draws the menu tree into its popup's surface.
    fn draw_menu_popup(&mut self) {
        let scale = self.logical_scale();
        let (origin, wanted, actual) = {
            let Some(popup) = self.menu.as_ref() else {
                return;
            };
            let size = popup.window.inner_size();
            let scale = i32::try_from(scale).unwrap_or(1);
            (
                popup.origin,
                (popup.size.0 * scale, popup.size.1 * scale),
                (
                    i32::try_from(size.width).unwrap_or(0),
                    i32::try_from(size.height).unwrap_or(0),
                ),
            )
        };
        // The window may not have taken the size the tree needs yet.
        if actual != wanted {
            self.sync_menu_window();
        }
        let Some(popup) = self.menu.as_ref() else {
            return;
        };
        let size = popup.window.inner_size();
        let Some(width) = NonZeroU32::new(size.width) else {
            tracing::debug!("the menu popup has no size yet");
            return;
        };
        let Some(height) = NonZeroU32::new(size.height) else {
            tracing::debug!("the menu popup has no size yet");
            return;
        };
        tracing::debug!(
            width = width.get(),
            height = height.get(),
            levels = popup.levels.len(),
            "the menu popup is drawn"
        );

        // Every level is drawn at its own place in the tree.
        let levels: Vec<DrawnLevel> = popup
            .levels
            .iter()
            .map(|level| DrawnLevel {
                items: level.items.clone(),
                layout: level.layout.clone(),
                hovered: level.hovered,
                at: (level.offset.0 - origin.0, level.offset.1 - origin.1),
            })
            .collect();
        let context = self.menu_context();
        let skin = self.app.active_skin();
        let scale = self.logical_scale();

        let mut canvas = SoftwareCanvas::new(width.get(), height.get());
        {
            let mut scaled = ScaledCanvas::new(&mut canvas, scale);
            for level in &levels {
                draw_menu(
                    &mut scaled,
                    &level.items,
                    &level.layout,
                    level.at,
                    &context,
                    level.hovered,
                    skin.palette,
                );
            }
        }

        let Some(popup) = self.menu.as_mut() else {
            return;
        };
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
        if let Some(popup) = &self.menu {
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

        for state in &mut self.windows {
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
            let place = (rect.x * display, rect.y * display);
            state.place = place;
            state
                .window
                .set_outer_position(winit::dpi::PhysicalPosition::new(place.0, place.1));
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
        let logical = self.logical_position(window_id, position);
        tracing::debug!(
            window = ?window_id,
            x = logical.0,
            y = logical.1,
            "the pointer moved"
        );
        self.cursor.insert(window_id, logical);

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
                self.activate_focus(event_loop);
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
    fn activate_focus(&mut self, event_loop: &ActiveEventLoop) {
        let Some(action) = self.app.focus_activation() else {
            return;
        };
        match action {
            UiAction::ToggleWindow(kind) => self.toggle_window_visible(event_loop, kind),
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
        // The window is where the application put it: the event answers a
        // move the application made itself, and following it would move the
        // window again, for ever.
        let place = self.windows[index].place;
        if !moved_by_the_user(place, (position.x, position.y)) {
            return;
        }

        // The place of the window is remembered, so the window comes back
        // where it was the next time the application starts.
        let kind = self.windows[index].kind;
        self.options
            .window_positions
            .set(kind, position.x, position.y);

        let size = self.windows[index].window.inner_size();
        let moving = Rect::new(
            position.x,
            position.y,
            i32::try_from(size.width).unwrap_or(0),
            i32::try_from(size.height).unwrap_or(0),
        );

        // The other windows, as the application knows them.
        let others: Vec<Rect> = self
            .windows
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, state)| {
                let size = state.window.inner_size();
                Rect::new(
                    state.place.0,
                    state.place.1,
                    i32::try_from(size.width).unwrap_or(0),
                    i32::try_from(size.height).unwrap_or(0),
                )
            })
            .collect();

        let ((x, y), neighbour) = snap_target(moving, &others, SNAP_THRESHOLD);

        // The window moved by this much, and the windows of its group move
        // with it: the original keeps the windows that were snapped
        // together together.
        let group = self.windows[index].group;
        let delta = (
            x - self.windows[index].place.0,
            y - self.windows[index].place.1,
        );
        let places: Vec<(i32, i32)> = self.windows.iter().map(|state| state.place).collect();
        let groups: Vec<usize> = self.windows.iter().map(|state| state.group).collect();
        let targets = group_places(&places, &groups, group, delta);
        for (state, target) in self.windows.iter_mut().zip(targets) {
            if target == state.place {
                continue;
            }
            state.place = target;
            state
                .window
                .set_outer_position(winit::dpi::PhysicalPosition::new(target.0, target.1));
        }

        // The window joins the group of the neighbour it snapped to, so that
        // the next drag moves them together. A window that is dragged away
        // from the others gets a group of its own and leaves theirs.
        self.windows[index].group = match neighbour {
            Some(other) => self.windows[other].group,
            None => self.next_group(),
        };
    }

    /// Takes the window of `kind` away, or brings it back.
    ///
    /// A window that is there is destroyed; one that is not is created at
    /// the place the layout gives it, or where it was moved to.
    fn toggle_window_visible(&mut self, event_loop: &ActiveEventLoop, kind: WindowKind) {
        if kind == WindowKind::Main {
            return;
        }
        if self.windows.iter().any(|state| state.kind == kind) {
            self.destroy_window(kind);
            return;
        }
        let layout = docked_layout((0, 0), self.layout_scale(), MAIN_WINDOW_SIZE.1);
        let rect = match kind {
            WindowKind::Main => layout.main,
            WindowKind::Equalizer => layout.eq,
            WindowKind::Playlist => layout.playlist,
            WindowKind::Visualization => layout.vis,
        };
        match self.make_window(event_loop, kind, rect) {
            Ok(state) => {
                state.window.request_redraw();
                self.windows.push(state);
            }
            Err(err) => tracing::warn!("cannot create the window: {err}"),
        }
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
                if self.is_menu_window(window_id) {
                    self.draw_menu_popup();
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
                    // The focus may still move to the popup of the menu, so
                    // the menu is closed once the focus has stayed outside
                    // it.
                    self.focus_outside_menu = 1;
                }
            }
            WindowEvent::CursorMoved {
                position,
                device_id: _,
            } => {
                if self.is_menu_window(window_id) {
                    let point = (physical_pixel(position.x), physical_pixel(position.y));
                    if let Some(popup) = self.menu.as_mut() {
                        popup.pointer = Some(point);
                    }
                    self.handle_menu_hover(point);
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
                if self.is_menu_window(window_id) {
                    if button == MouseButton::Left
                        && state == ElementState::Pressed
                        && let Some(point) = self.menu.as_ref().and_then(|popup| popup.pointer)
                    {
                        self.handle_menu_click(event_loop, point);
                    }
                } else if self.menu.is_some() && state == ElementState::Pressed {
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
                // The keys go to the popup, but they belong to the deepest
                // open level, the one the pointer is in.
                if let Some(popup) = self.menu.as_ref() {
                    let level = popup.levels.len().saturating_sub(1);
                    self.handle_menu_key(event_loop, level, &event);
                } else {
                    self.handle_keyboard(event_loop, window_id, &event);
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
        // The watchdog watches this tick: it says the application is
        // working, whatever the windows do.
        crate::diagnostics::tick();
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
        if self.menu.is_some() && self.focus_outside_menu > 0 {
            let focus_in_menu = self
                .focused
                .is_some_and(|window_id| self.is_menu_window(window_id));
            let (turns, close) = focus_outside_menu_turn(self.focus_outside_menu, focus_in_menu);
            self.focus_outside_menu = turns;
            if close {
                self.close_menu();
            }
        }

        // The submenu under the pointer opens once the pointer has rested on
        // it, so that a pointer sweeping over the menu opens nothing.
        let due = self.open_pending_submenu(now);

        for state in &self.windows {
            state.window.request_redraw();
        }
        // The popup is redrawn too, so the highlighted item follows the
        // pointer and the keyboard.
        if let Some(popup) = &self.menu {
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
        FOCUS_GRACE_TURNS, WindowPositions, display_scale_for, focus_outside_menu_turn,
        menu_button_position, pending_deadline, pending_submenu, reduce_motion,
        submenu_hover_elapsed, submenu_stays_open,
    };
    use crate::model::WindowKind;

    #[test]
    fn the_window_places_are_remembered() {
        let positions = WindowPositions::default();
        assert_eq!(positions.get(WindowKind::Main), None);
        positions.set(WindowKind::Main, 10, 20);
        positions.set(WindowKind::Playlist, 30, 40);
        assert_eq!(positions.get(WindowKind::Main), Some((10, 20)));
        assert_eq!(positions.get(WindowKind::Playlist), Some((30, 40)));
        // Setting a place again replaces it instead of adding a second one.
        positions.set(WindowKind::Main, 50, 60);
        assert_eq!(positions.get(WindowKind::Main), Some((50, 60)));
        assert_eq!(positions.all().len(), 2);
    }

    #[test]
    fn the_submenu_stays_open_while_the_pointer_crosses_the_panel() {
        // The pointer is over the border or the padding of the panel, not
        // over an entry of it: the submenu that is open stays open, or it
        // would vanish under the pointer on its way to it.
        assert!(submenu_stays_open(None, Some(2)));
        // The pointer is over the entry whose submenu is open.
        assert!(submenu_stays_open(Some(2), Some(2)));
        // The pointer is over another entry: the submenu closes, the way
        // the original does.
        assert!(!submenu_stays_open(Some(3), Some(2)));
        // The pointer is over an entry and no submenu is open.
        assert!(!submenu_stays_open(Some(2), None));
    }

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
