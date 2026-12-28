//! The main player window.
//!
//! The layout follows the classic 275×116 main window: a title bar, a time display and
//! title marquee, an info line and visualiser, six transport buttons, a position bar and
//! a right-hand column with volume, balance and the shuffle/repeat/EQ/playlist toggles.
//! Everything is expressed in logical pixels; [`render_main`] applies an integer scale.

use wa_core::PlaybackState;
use wa_player::RepeatMode;
use wa_skin::{MAIN_WINDOW_WIDTH, TITLEBAR_HEIGHT};

use super::draw_backdrop;
use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect};
use crate::model::{FocusTarget, HitTarget, TransportButton, UiAction, UiModel};
use crate::scale::ScaledCanvas;
use crate::skin::Skin;
use crate::strings::{StringId, current, current_format};
use crate::widgets::{
    draw_button, draw_centred_text, draw_focus_ring, draw_marquee, draw_slider, draw_toggle,
    draw_visualizer_bands, fraction_at, text_width,
};

/// Size of the main window in logical pixels.
pub const MAIN_WINDOW_SIZE: (u32, u32) = (275, 116);

/// Geometry of every part of the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainLayout {
    /// Title bar.
    pub title_bar: Rect,
    /// Time display.
    pub time_display: Rect,
    /// Track title marquee.
    pub title: Rect,
    /// Bitrate and sample-rate line.
    pub info: Rect,
    /// Visualisation area.
    pub visualizer: Rect,
    /// Transport buttons, in order.
    pub buttons: [(TransportButton, Rect); 6],
    /// Playback position bar.
    pub position_bar: Rect,
    /// Volume slider.
    pub volume: Rect,
    /// Balance slider.
    pub pan: Rect,
    /// Shuffle toggle.
    pub shuffle: Rect,
    /// Repeat toggle.
    pub repeat: Rect,
    /// Equalizer window toggle.
    pub equalizer_toggle: Rect,
    /// Playlist window toggle.
    pub playlist_toggle: Rect,
}

/// Returns the geometry of the main window.
#[must_use]
pub fn main_layout(skin: &Skin) -> MainLayout {
    MainLayout {
        title_bar: Rect::new(0, 0, 275, skin.title_bar_height),
        time_display: Rect::new(8, 18, 88, 20),
        title: Rect::new(104, 18, 163, 20),
        info: Rect::new(8, 42, 88, 14),
        volume: Rect::new(104, 42, 78, 12),
        pan: Rect::new(190, 42, 77, 12),
        visualizer: Rect::new(104, 60, 80, 16),
        shuffle: Rect::new(190, 60, 37, 14),
        repeat: Rect::new(232, 60, 37, 14),
        equalizer_toggle: Rect::new(190, 78, 37, 14),
        playlist_toggle: Rect::new(232, 78, 37, 14),
        buttons: [
            (TransportButton::Previous, Rect::new(8, 84, 26, 16)),
            (TransportButton::Play, Rect::new(38, 84, 26, 16)),
            (TransportButton::Pause, Rect::new(68, 84, 26, 16)),
            (TransportButton::Stop, Rect::new(98, 84, 26, 16)),
            (TransportButton::Next, Rect::new(128, 84, 26, 16)),
            (TransportButton::Eject, Rect::new(158, 84, 26, 16)),
        ],
        position_bar: Rect::new(8, 104, 176, 8),
    }
}

/// Returns the rectangle of the focused widget, if it has one.
#[must_use]
pub fn focus_rect(target: FocusTarget, layout: &MainLayout) -> Option<Rect> {
    match target.hit_target() {
        HitTarget::Button(button) => layout
            .buttons
            .iter()
            .find(|(candidate, _)| *candidate == button)
            .map(|(_, rect)| *rect),
        HitTarget::PositionBar => Some(layout.position_bar),
        HitTarget::VolumeSlider => Some(layout.volume),
        HitTarget::PanSlider => Some(layout.pan),
        HitTarget::ShuffleToggle => Some(layout.shuffle),
        HitTarget::RepeatToggle => Some(layout.repeat),
        HitTarget::EqualizerToggle => Some(layout.equalizer_toggle),
        HitTarget::PlaylistToggle => Some(layout.playlist_toggle),
        _ => None,
    }
}

/// Returns the part of the main window at `(x, y)`, in logical pixels.
#[must_use]
pub fn main_hit_test(x: i32, y: i32, skin: &Skin) -> Option<HitTarget> {
    let layout = main_layout(skin);

    if layout.title_bar.contains(x, y) {
        return Some(HitTarget::TitleBar);
    }
    if layout.time_display.contains(x, y) {
        return Some(HitTarget::TimeDisplay);
    }
    if layout.title.contains(x, y) {
        return Some(HitTarget::Title);
    }
    if layout.info.contains(x, y) {
        return Some(HitTarget::Info);
    }
    if layout.visualizer.contains(x, y) {
        return Some(HitTarget::Visualizer);
    }
    for (button, rect) in layout.buttons {
        if rect.contains(x, y) {
            return Some(HitTarget::Button(button));
        }
    }
    if layout.position_bar.contains(x, y) {
        return Some(HitTarget::PositionBar);
    }
    if layout.volume.contains(x, y) {
        return Some(HitTarget::VolumeSlider);
    }
    if layout.pan.contains(x, y) {
        return Some(HitTarget::PanSlider);
    }
    if layout.shuffle.contains(x, y) {
        return Some(HitTarget::ShuffleToggle);
    }
    if layout.repeat.contains(x, y) {
        return Some(HitTarget::RepeatToggle);
    }
    if layout.equalizer_toggle.contains(x, y) {
        return Some(HitTarget::EqualizerToggle);
    }
    if layout.playlist_toggle.contains(x, y) {
        return Some(HitTarget::PlaylistToggle);
    }

    None
}

/// Returns the action a click on `target` at `x` produces.
///
/// Sliders and the position bar use `x`; buttons and toggles ignore it. Targets that
/// only exist for the host — the title bar, the visualiser and the window toggles —
/// produce no action.
#[must_use]
pub fn main_action(target: HitTarget, x: i32, skin: &Skin) -> Option<UiAction> {
    let layout = main_layout(skin);

    match target {
        HitTarget::Button(TransportButton::Previous) => Some(UiAction::Previous),
        HitTarget::Button(TransportButton::Play) => Some(UiAction::Play),
        HitTarget::Button(TransportButton::Pause) => Some(UiAction::Pause),
        HitTarget::Button(TransportButton::Stop) => Some(UiAction::Stop),
        HitTarget::Button(TransportButton::Next) => Some(UiAction::Next),
        HitTarget::Button(TransportButton::Eject) => Some(UiAction::OpenFiles),
        HitTarget::PositionBar => Some(UiAction::Seek(fraction_at(layout.position_bar, x))),
        HitTarget::VolumeSlider => Some(UiAction::SetVolume(fraction_at(layout.volume, x))),
        HitTarget::PanSlider => Some(UiAction::SetPan(fraction_at(layout.pan, x) * 2.0 - 1.0)),
        HitTarget::ShuffleToggle => Some(UiAction::ToggleShuffle),
        HitTarget::RepeatToggle => Some(UiAction::CycleRepeat),
        HitTarget::TimeDisplay => Some(UiAction::ToggleTimeMode),
        HitTarget::TitleBar
        | HitTarget::Title
        | HitTarget::Info
        | HitTarget::Visualizer
        | HitTarget::EqualizerToggle
        | HitTarget::PlaylistToggle
        | HitTarget::PlaylistRow(_)
        | HitTarget::EqPreamp
        | HitTarget::EqBand(_) => None,
    }
}

/// Renders the main window into `canvas`, which must be [`MAIN_WINDOW_SIZE`] times
/// `scale`.
pub fn render_main(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin, scale: u32) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_main(canvas, model, skin);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_main(&mut scaled, model, skin);
}

/// Draws the window at logical scale.
fn draw_main(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin) {
    let layout = main_layout(skin.palette);
    canvas.clear(skin.palette.background);
    draw_backdrop(canvas, skin);

    // Sprites draw over the cleared background; the palette rects below
    // (time display, visualizer, buttons, ...) stay on top. A sprite only
    // counts when it has the layout geometry; wrong-size art falls back to
    // the palette drawing.
    let main = skin
        .sprite("main.bmp")
        .filter(|sprite| (sprite.width, sprite.height) == MAIN_WINDOW_SIZE);
    if let Some(main) = &main {
        canvas.blit(
            main,
            Rect::new(
                0,
                0,
                i32::try_from(main.width).unwrap_or(i32::MAX),
                i32::try_from(main.height).unwrap_or(i32::MAX),
            ),
        );
    }
    if let Some(titlebar) = skin
        .sprite("titlebar.bmp")
        .filter(|sprite| (sprite.width, sprite.height) == (MAIN_WINDOW_WIDTH, TITLEBAR_HEIGHT))
    {
        canvas.blit(
            &titlebar,
            Rect::new(
                0,
                0,
                i32::try_from(titlebar.width).unwrap_or(i32::MAX),
                i32::try_from(titlebar.height).unwrap_or(i32::MAX),
            ),
        );
    }
    if main.is_none() {
        canvas.fill_rect(layout.title_bar, skin.palette.title_bar);
        draw_centred_text(
            canvas,
            layout.title_bar,
            current(StringId::AppTitle),
            skin.palette.title_text,
        );
    }

    canvas.fill_rect(layout.time_display, skin.palette.panel);
    let time_text = model.time_text();
    // Long durations fall back to the small font so the text stays inside the display.
    let time_scale = if text_width(&time_text) * 2 + 8 <= layout.time_display.width {
        2
    } else {
        1
    };
    canvas.draw_text(
        layout.time_display.x + 4,
        layout.time_display.y + 2,
        &time_text,
        skin.palette.panel_text,
        time_scale,
    );

    canvas.fill_rect(layout.title, skin.palette.panel);
    draw_marquee(
        canvas,
        layout.title,
        &model.title_text(),
        model.title_scroll,
        skin.palette.text,
    );

    canvas.fill_rect(layout.info, skin.palette.panel);
    let rate = (model.status.output.sample_rate() / 1_000).to_string();
    let channels = model.status.output.channels().to_string();
    let info = current_format(
        StringId::MainInfoFormat,
        &[("rate", rate.as_str()), ("channels", channels.as_str())],
    );
    canvas.draw_text(
        layout.info.x + 2,
        layout.info.y + 3,
        &info,
        skin.palette.dim_text,
        1,
    );

    canvas.fill_rect(layout.visualizer, skin.palette.panel);
    draw_visualizer_bands(canvas, layout.visualizer, &model.bands, skin.palette);

    draw_main_controls(canvas, model, skin, &layout);

    if let Some(focus) = model.focus
        && let Some(rect) = focus_rect(focus, &layout)
    {
        draw_focus_ring(canvas, rect, skin.palette.focus);
    }

    if let Some(shape) = skin.mask("main") {
        canvas.apply_shape(&shape);
    }
}

/// Draws the transport buttons, sliders, and toggles over the main window.
fn draw_main_controls(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &MainLayout,
) {
    for (button, rect) in layout.buttons {
        let (label, active) = match button {
            TransportButton::Previous => (current(StringId::TransportPrevious), false),
            TransportButton::Play => (
                current(StringId::TransportPlay),
                model.status.state == PlaybackState::Playing,
            ),
            TransportButton::Pause => (
                current(StringId::TransportPause),
                model.status.state == PlaybackState::Paused,
            ),
            TransportButton::Stop => (current(StringId::TransportStop), false),
            TransportButton::Next => (current(StringId::TransportNext), false),
            TransportButton::Eject => (current(StringId::TransportEject), false),
        };
        draw_button(canvas, rect, label, active, skin.palette);
    }

    draw_slider(
        canvas,
        layout.position_bar,
        model.position_fraction().unwrap_or(0.0),
        skin.palette,
    );
    draw_slider(
        canvas,
        layout.volume,
        model.status.volume.get(),
        skin.palette,
    );
    draw_slider(
        canvas,
        layout.pan,
        f32::midpoint(model.status.pan.get(), 1.0),
        skin.palette,
    );

    draw_toggle(
        canvas,
        layout.shuffle,
        current(StringId::ToggleShuffle),
        model.status.shuffle,
        skin.palette,
    );
    draw_toggle(
        canvas,
        layout.repeat,
        current(StringId::ToggleRepeat),
        model.status.repeat != RepeatMode::Off,
        skin.palette,
    );
    draw_toggle(
        canvas,
        layout.equalizer_toggle,
        current(StringId::ToggleEqualizer),
        model.eq.enabled,
        skin.palette,
    );
    draw_toggle(
        canvas,
        layout.playlist_toggle,
        current(StringId::TogglePlaylist),
        !model.playlist.is_empty(),
        skin.palette,
    );
}
