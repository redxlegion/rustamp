//! The main player window.
//!
//! The layout follows the classic 275×116 main window: a title bar, a time display and
//! title marquee, an info line and visualiser, six transport buttons, a position bar and
//! a right-hand column with volume, balance and the shuffle/repeat/EQ/playlist toggles.
//! Everything is expressed in logical pixels; [`render_main`] applies an integer scale.

use wa_core::PlaybackState;
use wa_player::RepeatMode;
use wa_skin::{FontKind, MAIN_WINDOW_WIDTH, TITLEBAR_HEIGHT};

use super::draw_backdrop;
use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Color, Rect};
use crate::model::{FocusTarget, HitTarget, TransportButton, UiAction, UiModel};
use crate::scale::ScaledCanvas;
use crate::skin::Skin;
use crate::sprite_font::draw_sprite_text;
use crate::strings::{StringId, current, current_format};
use crate::widgets::{
    draw_button, draw_centred_text, draw_focus_ring, draw_marquee, draw_slider, draw_toggle,
    draw_visualizer_bands, fraction_at, round_to_i32, text_width,
};

/// Size of the main window in logical pixels.
pub const MAIN_WINDOW_SIZE: (u32, u32) = (275, 116);

/// Size of the main window in windowshade mode, in logical pixels.
pub const SHADE_WINDOW_SIZE: (u32, u32) = (275, 14);

/// Geometry of every part of the windowshade bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadeLayout {
    /// The title bar strip.
    pub title_bar: Rect,
    /// The small clock.
    pub clock: Rect,
    /// The analyser box.
    pub analyser: Rect,
    /// The mini transport buttons, in order.
    pub buttons: [(TransportButton, Rect); 6],
    /// The mini position slider.
    pub position: Rect,
    /// The shade button.
    pub shade_button: Rect,
    /// The close button.
    pub close_button: Rect,
}

/// Returns the geometry of the windowshade bar.
#[must_use]
pub fn shade_layout() -> ShadeLayout {
    ShadeLayout {
        title_bar: Rect::new(0, 0, 275, 14),
        clock: Rect::new(126, 4, 40, 6),
        analyser: Rect::new(78, 4, 39, 8),
        buttons: [
            (TransportButton::Previous, Rect::new(168, 2, 8, 10)),
            (TransportButton::Play, Rect::new(176, 2, 10, 10)),
            (TransportButton::Pause, Rect::new(186, 2, 9, 10)),
            (TransportButton::Stop, Rect::new(195, 2, 9, 10)),
            (TransportButton::Next, Rect::new(204, 2, 11, 10)),
            (TransportButton::Eject, Rect::new(215, 2, 10, 10)),
        ],
        position: Rect::new(226, 4, 17, 7),
        shade_button: Rect::new(254, 3, 9, 9),
        close_button: Rect::new(264, 3, 9, 9),
    }
}

/// Returns the part of the windowshade bar at `(x, y)`, in logical pixels.
#[must_use]
pub fn main_shade_hit_test(x: i32, y: i32) -> Option<HitTarget> {
    let layout = shade_layout();

    if layout.shade_button.contains(x, y) {
        return Some(HitTarget::ShadeButton);
    }
    if layout.close_button.contains(x, y) {
        return Some(HitTarget::CloseButton);
    }
    for (button, rect) in layout.buttons {
        if rect.contains(x, y) {
            return Some(HitTarget::Button(button));
        }
    }
    if layout.position.contains(x, y) {
        return Some(HitTarget::PositionBar);
    }
    // The rest of the bar is the window's drag handle, and a double click on
    // it restores the window, the way the classic does.
    if layout.title_bar.contains(x, y) {
        return Some(HitTarget::TitleBar);
    }
    None
}

/// Returns the action a click on `target` at `x` produces in windowshade mode.
#[must_use]
pub fn main_shade_action(target: HitTarget, x: i32) -> Option<UiAction> {
    let layout = shade_layout();

    match target {
        HitTarget::Button(TransportButton::Previous) => Some(UiAction::Previous),
        HitTarget::Button(TransportButton::Play) => Some(UiAction::Play),
        HitTarget::Button(TransportButton::Pause) => Some(UiAction::Pause),
        HitTarget::Button(TransportButton::Stop) => Some(UiAction::Stop),
        HitTarget::Button(TransportButton::Next) => Some(UiAction::Next),
        HitTarget::Button(TransportButton::Eject) => Some(UiAction::OpenFiles),
        HitTarget::PositionBar => Some(UiAction::Seek(fraction_at(layout.position, x))),
        _ => None,
    }
}

/// Geometry of every part of the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainLayout {
    /// Title bar.
    pub title_bar: Rect,
    /// The menu button in the title bar's top-left corner.
    pub menu_button: Rect,
    /// The minimize button in the title bar's top-right corner.
    pub minimize_button: Rect,
    /// The shade button in the title bar's top-right corner.
    pub shade_button: Rect,
    /// The close button in the title bar's top-right corner.
    pub close_button: Rect,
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

/// How far the position bar's thumb travels, in pixels.
///
/// The classic seeks over the part of the bar that is not under the thumb,
/// and the thumb is 29 pixels wide.
pub const POSITION_SPAN: i32 = 218;
/// How far the volume slider's knob travels, in pixels.
const VOLUME_SPAN: i32 = 51;
/// How far the balance slider's knob travels to either side, in pixels.
const BALANCE_SPAN: i32 = 12;

/// Returns the geometry of the main window.
///
/// The arrangement is the original's: the time is at the top left, the song
/// title beside it, the spectrum analyzer under the time, the bitrate and
/// the sample rate under the title, the sliders under them, the equalizer
/// and playlist buttons beside the sliders, the position bar under them and
/// the transport buttons at the bottom.
///
/// The places are the original's too, so that the art of a classic skin
/// lands where the skin draws it.
#[must_use]
pub fn main_layout(skin: &Skin) -> MainLayout {
    MainLayout {
        title_bar: Rect::new(0, 0, 275, skin.title_bar_height),
        menu_button: Rect::new(6, 3, 9, 9),
        minimize_button: Rect::new(244, 3, 9, 9),
        shade_button: Rect::new(254, 3, 9, 9),
        close_button: Rect::new(264, 3, 9, 9),
        time_display: Rect::new(36, 26, 51, 13),
        title: Rect::new(111, 27, 154, 6),
        visualizer: Rect::new(24, 43, 76, 16),
        info: Rect::new(111, 43, 63, 12),
        volume: Rect::new(107, 57, 68, 13),
        pan: Rect::new(177, 57, 38, 13),
        equalizer_toggle: Rect::new(219, 58, 23, 12),
        playlist_toggle: Rect::new(242, 58, 23, 12),
        shuffle: Rect::new(164, 89, 46, 15),
        repeat: Rect::new(210, 89, 28, 15),
        buttons: [
            (TransportButton::Previous, Rect::new(16, 88, 23, 18)),
            (TransportButton::Play, Rect::new(39, 88, 23, 18)),
            (TransportButton::Pause, Rect::new(62, 88, 23, 18)),
            (TransportButton::Stop, Rect::new(85, 88, 23, 18)),
            (TransportButton::Next, Rect::new(108, 88, 23, 18)),
            (TransportButton::Eject, Rect::new(136, 89, 22, 16)),
        ],
        position_bar: Rect::new(16, 72, 248, 10),
    }
}

/// The fraction of the position bar at `x`.
///
/// The classic seeks over the part of the bar that is not under the thumb.
fn position_fraction_at(rect: Rect, x: i32) -> f32 {
    let offset = x - rect.x - 2;
    (offset as f32 / POSITION_SPAN as f32).clamp(0.0, 1.0)
}

/// The volume at `x`.
///
/// The classic's knob travels 51 pixels.
fn volume_fraction_at(rect: Rect, x: i32) -> f32 {
    let offset = x - rect.x;
    (offset as f32 / VOLUME_SPAN as f32).clamp(0.0, 1.0)
}

/// The balance at `x`.
///
/// The classic's knob travels 12 pixels to either side of the middle.
fn pan_fraction_at(rect: Rect, x: i32) -> f32 {
    let offset = x - rect.x - 12;
    (offset as f32 / BALANCE_SPAN as f32).clamp(-1.0, 1.0)
}

/// The level of the volume slider, in steps of 255.
///
/// The classic keeps 28 backgrounds for the slider, and the level picks
/// the one that is drawn.
fn volume_level(volume: f32) -> u8 {
    let level = round_to_i32(volume.clamp(0.0, 1.0) * 255.0);
    u8::try_from(level).unwrap_or(u8::MAX)
}

/// The level of the balance slider, in steps of 127.
fn balance_level(pan: f32) -> u8 {
    let level = round_to_i32(pan.abs().clamp(0.0, 1.0) * 127.0);
    u8::try_from(level).unwrap_or(u8::MAX)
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

    // The title bar's buttons win over the title bar itself, which is the
    // window's drag handle.
    if layout.menu_button.contains(x, y) {
        return Some(HitTarget::MenuButton);
    }
    if layout.minimize_button.contains(x, y) {
        return Some(HitTarget::MinimizeButton);
    }
    if layout.shade_button.contains(x, y) {
        return Some(HitTarget::ShadeButton);
    }
    if layout.close_button.contains(x, y) {
        return Some(HitTarget::CloseButton);
    }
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
        HitTarget::PositionBar => {
            Some(UiAction::Seek(position_fraction_at(layout.position_bar, x)))
        }
        HitTarget::VolumeSlider => Some(UiAction::SetVolume(volume_fraction_at(layout.volume, x))),
        HitTarget::PanSlider => Some(UiAction::SetPan(pan_fraction_at(layout.pan, x))),
        HitTarget::ShuffleToggle => Some(UiAction::ToggleShuffle),
        HitTarget::RepeatToggle => Some(UiAction::CycleRepeat),
        HitTarget::TimeDisplay => Some(UiAction::ToggleTimeMode),
        HitTarget::TitleBar
        | HitTarget::MenuButton
        | HitTarget::MinimizeButton
        | HitTarget::ShadeButton
        | HitTarget::CloseButton
        | HitTarget::Title
        | HitTarget::Info
        | HitTarget::Visualizer
        | HitTarget::EqualizerToggle
        | HitTarget::PlaylistToggle
        | HitTarget::PlaylistRow(_)
        | HitTarget::EqPreamp
        | HitTarget::EqBand(_)
        | HitTarget::EqOn
        | HitTarget::EqAuto
        | HitTarget::PlaylistButton(_) => None,
    }
}

/// Renders the main window into `canvas`, which must be [`MAIN_WINDOW_SIZE`] times
/// `scale`.
///
/// `active` says whether the window has the focus, and `shaded` whether it is
/// drawn as the windowshade bar.
pub fn render_main(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
    active: bool,
    shaded: bool,
    pressed: Option<HitTarget>,
) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_main(canvas, model, skin, active, shaded, pressed);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_main(&mut scaled, model, skin, active, shaded, pressed);
}

/// Renders the main window in windowshade mode into `canvas`, which must be
/// [`SHADE_WINDOW_SIZE`] times `scale`.
///
/// The bar carries the classic's small clock, the analyser box, the six mini
/// transport buttons and the mini position slider.
pub fn render_main_shaded(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
    active: bool,
    pressed: Option<HitTarget>,
) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_main_shaded(canvas, model, skin, active, pressed);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_main_shaded(&mut scaled, model, skin, active, pressed);
}

/// Draws the windowshade bar at logical scale.
fn draw_main_shaded(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    active: bool,
    pressed: Option<HitTarget>,
) {
    let layout = shade_layout();
    canvas.clear(skin.palette.background);

    let strip = skin.title_bar_strip(active, true);
    match &strip {
        Some(strip) => canvas.blit(
            strip,
            Rect::new(
                0,
                0,
                i32::try_from(strip.width).unwrap_or(i32::MAX),
                i32::try_from(strip.height).unwrap_or(i32::MAX),
            ),
        ),
        None => canvas.fill_rect(layout.title_bar, skin.palette.title_bar),
    }

    // The shade and close buttons; the strip carries the rest of the bar's art.
    let art = skin.title_bar_art();
    if let Some(art) = &art {
        let shade = if pressed == Some(HitTarget::ShadeButton) {
            &art.shade_shaded_pressed
        } else {
            &art.shade_shaded
        };
        let close = if pressed == Some(HitTarget::CloseButton) {
            &art.close_pressed
        } else {
            &art.close
        };
        canvas.blit(shade, layout.shade_button);
        canvas.blit(close, layout.close_button);
    } else {
        draw_centred_text(canvas, layout.shade_button, "^", skin.palette.button_text);
        draw_centred_text(canvas, layout.close_button, "X", skin.palette.button_text);
    }

    draw_shade_clock(canvas, model, skin, &layout);
    draw_shade_analyser(canvas, model, skin, &layout);
    if strip.is_none() {
        // The strip carries the transport buttons' art, so nothing is drawn
        // over it; without the strip the palette draws them.
        draw_shade_transport_buttons(canvas, model, skin, &layout);
    }
    draw_shade_position(canvas, model, skin, &layout);
}

/// Draws the windowshade bar's mini transport buttons.
///
/// The buttons are only a few pixels wide, so their icons are drawn as pixels
/// rather than as text.
fn draw_shade_transport_buttons(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &ShadeLayout,
) {
    for (button, rect) in layout.buttons {
        let active = match button {
            TransportButton::Play => model.status.state == PlaybackState::Playing,
            TransportButton::Pause => model.status.state == PlaybackState::Paused,
            _ => false,
        };
        canvas.fill_rect(
            rect,
            if active {
                skin.palette.button_active
            } else {
                skin.palette.button
            },
        );
        draw_shade_transport_icon(canvas, button, rect, skin.palette.button_text);
    }
}

/// Draws the icon of a mini transport button.
fn draw_shade_transport_icon(
    canvas: &mut impl Canvas,
    button: TransportButton,
    rect: Rect,
    color: Color,
) {
    let centre = rect.x + rect.width / 2;
    let top = rect.y + (rect.height - 4) / 2;
    match button {
        TransportButton::Previous => {
            // A triangle pointing left, and the bar before it.
            canvas.fill_rect(Rect::new(centre - 4, top + 1, 1, 3), color);
            for (row, width) in [2_i32, 3, 3, 2].into_iter().enumerate() {
                let y = top + i32::try_from(row).unwrap_or_default();
                canvas.fill_rect(Rect::new(centre + 1 - width, y, width, 1), color);
            }
        }
        TransportButton::Play => {
            for (row, width) in [2_i32, 3, 3, 2].into_iter().enumerate() {
                let y = top + i32::try_from(row).unwrap_or_default();
                canvas.fill_rect(Rect::new(centre - 2, y, width, 1), color);
            }
        }
        TransportButton::Pause => {
            canvas.fill_rect(Rect::new(centre - 2, top + 1, 1, 3), color);
            canvas.fill_rect(Rect::new(centre, top + 1, 1, 3), color);
        }
        TransportButton::Stop => {
            canvas.fill_rect(Rect::new(centre - 2, top, 4, 4), color);
        }
        TransportButton::Next => {
            // A triangle pointing right, and the bar after it.
            for (row, width) in [2_i32, 3, 3, 2].into_iter().enumerate() {
                let y = top + i32::try_from(row).unwrap_or_default();
                canvas.fill_rect(Rect::new(centre - 2, y, width, 1), color);
            }
            canvas.fill_rect(Rect::new(centre + 1, top + 1, 1, 3), color);
        }
        TransportButton::Eject => {
            // A triangle pointing up.
            canvas.fill_rect(Rect::new(centre, top, 1, 1), color);
            canvas.fill_rect(Rect::new(centre - 1, top + 1, 3, 1), color);
            canvas.fill_rect(Rect::new(centre - 2, top + 2, 5, 1), color);
        }
    }
}

/// Draws the small clock of the windowshade bar.
fn draw_shade_clock(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &ShadeLayout,
) {
    let text = model.time_text();
    // The original's windowshade clock: the sign of the remaining time at
    // 126, the hundreds of the minutes at 129, the tens at 134, the units at
    // 139, the colon at 144, the tens of the seconds at 147 and the units at
    // 152.
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.as_str()),
    };
    let (minutes, seconds) = digits.split_once(':').unwrap_or((digits, "00"));
    let mut minute_digits = minutes.chars().rev();
    let units = minute_digits.next();
    let tens = minute_digits.next();
    let hundreds = minute_digits.next();
    let mut second_digits = seconds.chars();
    let second_tens = second_digits.next();
    let second_units = second_digits.next();

    let mut parts: Vec<(i32, char)> = Vec::new();
    if sign {
        parts.push((layout.clock.x, '-'));
    }
    if let Some(hundreds) = hundreds {
        parts.push((layout.clock.x + 3, hundreds));
    }
    if let Some(tens) = tens {
        parts.push((layout.clock.x + 8, tens));
    }
    if let Some(units) = units {
        parts.push((layout.clock.x + 13, units));
    }
    parts.push((layout.clock.x + 18, ':'));
    if let Some(second_tens) = second_tens {
        parts.push((layout.clock.x + 21, second_tens));
    }
    if let Some(second_units) = second_units {
        parts.push((layout.clock.x + 26, second_units));
    }

    if let Some(font) = skin.sprite_font(FontKind::Text) {
        // The skin's glyphs are 5 pixels wide, so every part goes where the
        // original puts it.
        for (x, part) in &parts {
            let text = part.to_string();
            draw_sprite_text(
                canvas,
                &font,
                *x,
                layout.clock.y,
                &text,
                skin.palette.panel_text,
            );
        }
    } else {
        // The built-in font's cells are 8 pixels wide, so the whole time
        // fits the box from its left edge.
        canvas.draw_text(
            layout.clock.x,
            layout.clock.y,
            &text,
            skin.palette.panel_text,
            1,
        );
    }
}

/// Draws the analyser box of the windowshade bar.
///
/// The bands are gathered into the box's columns, so the whole spectrum shows
/// in the few pixels the box has.
fn draw_shade_analyser(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &ShadeLayout,
) {
    let rect = layout.analyser;
    let columns = rect.width.max(1);
    if model.bands.is_empty() || rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let per_column = model
        .bands
        .len()
        .div_ceil(usize::try_from(columns).unwrap_or(1))
        .max(1);

    for column in 0..columns {
        let start = usize::try_from(column).unwrap_or(0) * per_column;
        let end = (start + per_column).min(model.bands.len());
        if start >= end {
            break;
        }
        let level = model.bands[start..end]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            .clamp(0.0, 1.0);
        let height = round_to_i32(rect.height as f32 * level);
        if height <= 0 {
            continue;
        }
        canvas.fill_rect(
            Rect::new(rect.x + column, rect.bottom() - height, 1, height),
            skin.palette.visualizer_bar,
        );
    }
}

/// Draws the mini position slider of the windowshade bar.
fn draw_shade_position(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &ShadeLayout,
) {
    let rect = layout.position;
    let fraction = model.position_fraction().unwrap_or(0.0);
    // The original's knob: the position of the song in 256ths, times 12 over
    // 256, plus one, and never past the end of the track.
    let position = round_to_i32(fraction * 256.0);
    let offset = (position * 12 / 256 + 1).clamp(1, 13);

    // The classic has three knob shapes; the position picks one.
    let shape = if offset < 6 {
        0
    } else if offset < 9 {
        1
    } else {
        2
    };
    let art = skin.cut("titlebar.bmp", 0, 36, 17, 7);
    let knob = skin.cut("titlebar.bmp", 17 + shape * 3, 36, 3, 7);
    if let (Some(track), Some(knob)) = (art, knob) {
        canvas.blit(&track, rect);
        canvas.blit(&knob, Rect::new(rect.x + offset, rect.y, 3, rect.height));
    } else {
        canvas.fill_rect(rect, skin.palette.slider_track);
        canvas.fill_rect(
            Rect::new(rect.x + offset, rect.y, 3, rect.height),
            skin.palette.slider_knob,
        );
    }
}

/// Draws the window at logical scale.
fn draw_main(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    active: bool,
    shaded: bool,
    pressed: Option<HitTarget>,
) {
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
    // The classic skin's title bar strip carries the button art and the
    // window's state; a skin with a plain 275×14 bar is drawn whole.
    let strip = skin.title_bar_strip(active, shaded);
    let plain = skin
        .sprite("titlebar.bmp")
        .filter(|sprite| (sprite.width, sprite.height) == (MAIN_WINDOW_WIDTH, TITLEBAR_HEIGHT));
    if let Some(strip) = &strip {
        canvas.blit(
            strip,
            Rect::new(
                0,
                0,
                i32::try_from(strip.width).unwrap_or(i32::MAX),
                i32::try_from(strip.height).unwrap_or(i32::MAX),
            ),
        );
    } else if let Some(plain) = &plain {
        canvas.blit(
            plain,
            Rect::new(
                0,
                0,
                i32::try_from(plain.width).unwrap_or(i32::MAX),
                i32::try_from(plain.height).unwrap_or(i32::MAX),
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
    draw_title_bar_buttons(canvas, skin, &layout, shaded, pressed);

    // A skin's own background carries the boxes of the time display, the
    // song title and the analyser, so the palette's boxes are only drawn
    // when the skin has no background of its own.
    if main.is_none() {
        canvas.fill_rect(layout.time_display, skin.palette.panel);
    }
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

    if main.is_none() {
        canvas.fill_rect(layout.title, skin.palette.panel);
    }
    draw_marquee(
        canvas,
        layout.title,
        &model.title_text(),
        model.title_scroll,
        skin.palette.text,
    );

    draw_main_info(canvas, model, skin, layout.info, main.is_none());

    if main.is_none() {
        canvas.fill_rect(layout.visualizer, skin.palette.panel);
    }
    // The classic groups the bands in fours and draws one bar per group.
    let bars = crate::widgets::grouped_bands(&model.bands);
    draw_visualizer_bands(canvas, layout.visualizer, &bars, skin.palette);

    draw_main_controls(canvas, model, skin, &layout, pressed);

    if let Some(focus) = model.focus
        && let Some(rect) = focus_rect(focus, &layout)
    {
        draw_focus_ring(canvas, rect, skin.palette.focus);
    }

    if let Some(shape) = skin.mask("main") {
        canvas.apply_shape(&shape);
    }
}

/// Draws the bitrate and the sample rate of the track.
///
/// The original shows them under the song title, between it and the volume
/// slider. A skin's own background carries the boxes they sit in, so they
/// are only filled in when the skin has no background of its own.
fn draw_main_info(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    rect: Rect,
    fill: bool,
) {
    if fill {
        canvas.fill_rect(rect, skin.palette.panel);
    }
    let bitrate = model
        .status
        .bitrate
        .map_or_else(|| "-".to_owned(), |bits| (bits / 1_000).to_string());
    let rate = (model.status.track_rate / 1_000).to_string();
    let info = current_format(
        StringId::MainInfoFormat,
        &[("bitrate", bitrate.as_str()), ("rate", rate.as_str())],
    );
    canvas.draw_text(rect.x + 2, rect.y + 2, &info, skin.palette.dim_text, 1);
}

/// Draws the title bar's four buttons.
///
/// A classic skin's button art is cut from `titlebar.bmp`; a skin without it
/// gets the buttons drawn with the built-in palette.
fn draw_title_bar_buttons(
    canvas: &mut impl Canvas,
    skin: &ActiveSkin,
    layout: &MainLayout,
    shaded: bool,
    pressed: Option<HitTarget>,
) {
    let buttons = super::chrome::title_buttons();
    if skin.title_bar_art().is_none() {
        // Without the classic's art the menu button is a palette button too.
        canvas.fill_rect(layout.menu_button, skin.palette.button);
        draw_centred_text(canvas, layout.menu_button, "=", skin.palette.button_text);
    }
    super::chrome::draw_title_buttons(canvas, skin, &buttons, shaded, pressed);
    if let Some(art) = skin.title_bar_art() {
        let icon = if pressed == Some(HitTarget::MenuButton) {
            &art.icon_pressed
        } else {
            &art.icon
        };
        canvas.blit(icon, layout.menu_button);
    }
}

/// Draws the transport buttons, sliders, and toggles over the main window.
///
/// A classic skin's art is used where the skin has it: the transport
/// buttons from `cbuttons.bmp`, the shuffle, repeat and window toggles
/// from `shufrep.bmp`, the sliders from `volume.bmp` and `balance.bmp` and
/// the position bar from `posbar.bmp`. A skin without the art gets the
/// palette's buttons.
fn draw_main_controls(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &MainLayout,
    pressed: Option<HitTarget>,
) {
    for (index, (button, rect)) in layout.buttons.iter().enumerate() {
        let is_pressed = pressed == Some(HitTarget::Button(*button));
        if let Some(sprite) = skin.transport_button(index, is_pressed) {
            canvas.blit(&sprite, *rect);
            continue;
        }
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
        draw_button(canvas, *rect, label, active, skin.palette);
    }

    draw_position_bar(canvas, model, skin, layout, pressed);
    draw_volume_slider(canvas, model, skin, layout, pressed);
    draw_balance_slider(canvas, model, skin, layout, pressed);

    let shuffle = model.status.shuffle;
    let repeat = model.status.repeat != RepeatMode::Off;
    match skin.shuffle_button(shuffle, pressed == Some(HitTarget::ShuffleToggle)) {
        Some(sprite) => canvas.blit(&sprite, layout.shuffle),
        None => draw_toggle(
            canvas,
            layout.shuffle,
            current(StringId::ToggleShuffle),
            shuffle,
            skin.palette,
        ),
    }
    match skin.repeat_button(repeat, pressed == Some(HitTarget::RepeatToggle)) {
        Some(sprite) => canvas.blit(&sprite, layout.repeat),
        None => draw_toggle(
            canvas,
            layout.repeat,
            current(StringId::ToggleRepeat),
            repeat,
            skin.palette,
        ),
    }
    let equalizer = model.equalizer_open;
    match skin.equalizer_button(equalizer, pressed == Some(HitTarget::EqualizerToggle)) {
        Some(sprite) => canvas.blit(&sprite, layout.equalizer_toggle),
        None => draw_toggle(
            canvas,
            layout.equalizer_toggle,
            current(StringId::ToggleEqualizer),
            equalizer,
            skin.palette,
        ),
    }
    let playlist = model.playlist_open;
    match skin.playlist_button(playlist, pressed == Some(HitTarget::PlaylistToggle)) {
        Some(sprite) => canvas.blit(&sprite, layout.playlist_toggle),
        None => draw_toggle(
            canvas,
            layout.playlist_toggle,
            current(StringId::TogglePlaylist),
            playlist,
            skin.palette,
        ),
    }
}

/// Draws the position bar, with the skin's own bar and thumb.
fn draw_position_bar(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &MainLayout,
    pressed: Option<HitTarget>,
) {
    let fraction = model.position_fraction().unwrap_or(0.0).clamp(0.0, 1.0);
    let Some(background) = skin.position_background() else {
        draw_slider(canvas, layout.position_bar, fraction, skin.palette);
        return;
    };
    canvas.blit(&background, layout.position_bar);
    let Some(thumb) = skin.position_thumb(pressed == Some(HitTarget::PositionBar)) else {
        return;
    };
    let x = layout.position_bar.x + 2 + round_to_i32(POSITION_SPAN as f32 * fraction);
    canvas.blit(
        &thumb,
        Rect::new(x, layout.position_bar.y, 29, layout.position_bar.height),
    );
}

/// Draws the volume slider, with the skin's own bar and knob.
fn draw_volume_slider(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &MainLayout,
    pressed: Option<HitTarget>,
) {
    let volume = model.status.volume.get().clamp(0.0, 1.0);
    let Some(background) = skin.volume_background(volume_level(volume)) else {
        draw_slider(canvas, layout.volume, volume, skin.palette);
        return;
    };
    canvas.blit(&background, layout.volume);
    let Some(knob) = skin.volume_knob(pressed == Some(HitTarget::VolumeSlider)) else {
        return;
    };
    let x = layout.volume.x + round_to_i32(VOLUME_SPAN as f32 * volume);
    canvas.blit(&knob, Rect::new(x, layout.volume.y + 1, 14, 11));
}

/// Draws the balance slider, with the skin's own bar and knob.
fn draw_balance_slider(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    layout: &MainLayout,
    pressed: Option<HitTarget>,
) {
    let pan = model.status.pan.get().clamp(-1.0, 1.0);
    let Some(background) = skin.balance_background(balance_level(pan)) else {
        draw_slider(canvas, layout.pan, f32::midpoint(pan, 1.0), skin.palette);
        return;
    };
    canvas.blit(&background, layout.pan);
    let Some(knob) = skin.balance_knob(pressed == Some(HitTarget::PanSlider)) else {
        return;
    };
    let x = layout.pan.x + 12 + round_to_i32(12.0 * pan);
    canvas.blit(&knob, Rect::new(x, layout.pan.y + 1, 14, 11));
}
