//! Desktop interface for rustamp.
//!
//! The interface is a retained model rendered through the [`Canvas`] trait. This crate
//! ships the CPU rasteriser that ADR-0008 specifies as the software backend; it is used
//! for tests, snapshots and window presentation.

#![deny(unsafe_code)]

pub mod active;
pub mod app;
pub mod canvas;
pub mod diagnostics;
pub mod error;
pub mod font;
pub mod gpu;
// `host` is the one module that talks to softbuffer/winit. It is the only place unsafe
// is allowed, and only inside the two documented raw-handle interop impls.
#[allow(unsafe_code)]
pub mod host;
pub mod menu;
pub mod model;
pub mod scale;
pub mod skin;
pub mod snapshot;
pub mod software;
pub mod sprite_font;
pub mod strings;
pub mod widgets;
pub mod windows;

pub use active::ActiveSkin;
pub use app::{SkinLoadEvent, UiApp, UiSettings};
pub use canvas::{Canvas, Color, Rect, Shape, Sprite};
pub use error::UiError;
pub use gpu::{Backend, BackendChoice, GpuCanvas, GpuContext, GpuHardware, choose_backend};
pub use host::reduced_motion;
pub use host::{
    HostOptions, MenuLevelRect, MenuOpenState, MenuPopupRect, MenuTreeBounds, SkinSource,
    WindowLayout, WindowPlacement, WindowPositions, binding_for, clamped_index, docked_layout,
    focus_key_action, gpu_path_verdict, group_places, menu_popup_position, menu_tree_bounds,
    moved_by_the_user, popup_target, run, shade_height, skins_in_dir, snap_position, snap_target,
    submenu_offset, submenu_opens_left,
};
pub use menu::{
    Accelerator, BINDINGS, HostCommand, MenuBinding, MenuBindingAction, MenuCommand, MenuContext,
    MenuItem, MenuKey, MenuModifiers, MenuOutcome, MenuState, main_menu, menu_outcome,
};
pub use model::{
    FocusTarget, HitTarget, PlaylistButton, PlaylistRow, TimeMode, TransportButton, UiAction,
    UiModel, WindowKind,
};
pub use scale::ScaledCanvas;
pub use skin::Skin;
pub use snapshot::{encode_png, render_snapshot};
pub use software::SoftwareCanvas;
pub use sprite_font::draw_sprite_text;
pub use strings::{StringId, Strings};
pub use windows::draw_backdrop;
pub use windows::equalizer::{
    EQ_WINDOW_SIZE, EqualizerLayout, equalizer_action, equalizer_hit_test, equalizer_layout,
    render_equalizer,
};
pub use windows::main::{
    MAIN_WINDOW_SIZE, MainLayout, POSITION_SPAN, SHADE_WINDOW_SIZE, ShadeLayout, focus_rect,
    main_action, main_hit_test, main_layout, main_shade_action, main_shade_hit_test, render_main,
    render_main_shaded, shade_layout,
};
pub use windows::playlist::{
    PLAYLIST_ROW_HEIGHT, PLAYLIST_WINDOW_SIZE, PlaylistLayout, playlist_action, playlist_hit_test,
    playlist_layout, render_playlist,
};
pub use windows::visualization::{
    VIS_WINDOW_SIZE, VisualizationLayout, render_visualization, visualization_action,
    visualization_hit_test, visualization_layout,
};
