//! The main player window.
//!
//! The layout follows the classic 275×116 main window: a title bar, a time display and
//! title marquee, an info line and visualiser, six transport buttons, a position bar and
//! a right-hand column with volume, balance and the shuffle/repeat/EQ/playlist toggles.
//! Everything is expressed in logical pixels; [`render_main`] applies an integer scale.

use wa_core::PlaybackState;
use wa_player::RepeatMode;

use crate::canvas::{Canvas, Rect};
use crate::model::{HitTarget, TransportButton, UiAction, UiModel};
use crate::scale::ScaledCanvas;
use crate::skin::Skin;
use crate::widgets::{
    draw_button, draw_centred_text, draw_marquee, draw_slider, draw_toggle, fraction_at,
    round_to_i32, text_width,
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
        HitTarget::PositionBar => Some(UiAction::Seek(fraction_at(layout.position_bar, x))),
        HitTarget::VolumeSlider => Some(UiAction::SetVolume(fraction_at(layout.volume, x))),
        HitTarget::PanSlider => Some(UiAction::SetPan(fraction_at(layout.pan, x) * 2.0 - 1.0)),
        HitTarget::ShuffleToggle => Some(UiAction::ToggleShuffle),
        HitTarget::RepeatToggle => Some(UiAction::CycleRepeat),
        HitTarget::TimeDisplay => Some(UiAction::ToggleTimeMode),
        HitTarget::Button(TransportButton::Eject)
        | HitTarget::TitleBar
        | HitTarget::Title
        | HitTarget::Info
        | HitTarget::Visualizer
        | HitTarget::EqualizerToggle
        | HitTarget::PlaylistToggle => None,
    }
}

/// Renders the main window into `canvas`, which must be [`MAIN_WINDOW_SIZE`] times
/// `scale`.
pub fn render_main(canvas: &mut impl Canvas, model: &UiModel, skin: &Skin, scale: u32) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_main(canvas, model, skin);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_main(&mut scaled, model, skin);
}

/// Draws the window at logical scale.
fn draw_main(canvas: &mut impl Canvas, model: &UiModel, skin: &Skin) {
    let layout = main_layout(skin);
    canvas.clear(skin.background);

    canvas.fill_rect(layout.title_bar, skin.title_bar);
    draw_centred_text(canvas, layout.title_bar, "WINAMP-RS", skin.title_text);

    canvas.fill_rect(layout.time_display, skin.panel);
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
        skin.panel_text,
        time_scale,
    );

    canvas.fill_rect(layout.title, skin.panel);
    draw_marquee(
        canvas,
        layout.title,
        &model.title_text(),
        model.title_scroll,
        skin.text,
    );

    canvas.fill_rect(layout.info, skin.panel);
    let info = format!(
        "{} kHz  {} ch",
        model.status.output.sample_rate() / 1_000,
        model.status.output.channels()
    );
    canvas.draw_text(
        layout.info.x + 2,
        layout.info.y + 3,
        &info,
        skin.dim_text,
        1,
    );

    canvas.fill_rect(layout.visualizer, skin.panel);
    draw_bands(canvas, layout.visualizer, &model.bands, skin);

    for (button, rect) in layout.buttons {
        let (label, active) = match button {
            TransportButton::Previous => ("|<", false),
            TransportButton::Play => (">", model.status.state == PlaybackState::Playing),
            TransportButton::Pause => ("||", model.status.state == PlaybackState::Paused),
            TransportButton::Stop => ("[]", false),
            TransportButton::Next => (">|", false),
            TransportButton::Eject => ("^", false),
        };
        draw_button(canvas, rect, label, active, skin);
    }

    draw_slider(
        canvas,
        layout.position_bar,
        model.position_fraction().unwrap_or(0.0),
        skin,
    );
    draw_slider(canvas, layout.volume, model.status.volume.get(), skin);
    draw_slider(
        canvas,
        layout.pan,
        f32::midpoint(model.status.pan.get(), 1.0),
        skin,
    );

    draw_toggle(canvas, layout.shuffle, "SHUF", model.status.shuffle, skin);
    draw_toggle(
        canvas,
        layout.repeat,
        "REP",
        model.status.repeat != RepeatMode::Off,
        skin,
    );
    draw_toggle(
        canvas,
        layout.equalizer_toggle,
        "EQ",
        model.eq.enabled,
        skin,
    );
    draw_toggle(
        canvas,
        layout.playlist_toggle,
        "PL",
        !model.playlist.is_empty(),
        skin,
    );
}

/// Draws the visualisation bars inside `rect`.
fn draw_bands(canvas: &mut impl Canvas, rect: Rect, bands: &[f32], skin: &Skin) {
    if bands.is_empty() || rect.width <= 0 || rect.height <= 0 {
        return;
    }

    let count = i32::try_from(bands.len()).unwrap_or(1).max(1);
    let bar_width = (rect.width / count).max(1);

    for (index, level) in bands.iter().enumerate() {
        let height = round_to_i32(rect.height as f32 * level.clamp(0.0, 1.0));
        if height <= 0 {
            continue;
        }

        let offset = i32::try_from(index).unwrap_or(0) * bar_width;
        if offset >= rect.width {
            break;
        }

        canvas.fill_rect(
            Rect::new(
                rect.x + offset,
                rect.bottom() - height,
                bar_width.min(rect.width - offset),
                height,
            ),
            skin.visualizer_bar,
        );
    }
}
