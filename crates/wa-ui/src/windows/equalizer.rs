//! The equalizer window: preamp plus ten graphic-equalizer bands.

use wa_dsp::EQ_MAX_DB;

use super::draw_backdrop;
use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect};
use crate::model::{HitTarget, UiAction, UiModel};
use crate::scale::ScaledCanvas;
use crate::skin::Skin;
use crate::strings::{StringId, current};
use crate::widgets::{draw_centred_text, draw_vertical_slider};

/// Size of the equalizer window in logical pixels.
pub const EQ_WINDOW_SIZE: (u32, u32) = (275, 116);

/// Geometry of every part of the equalizer window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EqualizerLayout {
    /// Title bar.
    pub title_bar: Rect,
    /// The menu button in the title bar's top-left corner.
    pub menu_button: Rect,
    /// The title bar's minimize, shade and close buttons.
    pub buttons: crate::windows::chrome::TitleButtons,
    /// The equalizer's on button.
    pub on_button: Rect,
    /// The equalizer's auto button.
    pub auto_button: Rect,
    /// Preamp slider.
    pub preamp: Rect,
    /// Band sliders, in band order.
    pub bands: [Rect; 10],
    /// Preamp label area.
    pub preamp_label: Rect,
}

/// Returns the geometry of the equalizer window.
#[must_use]
pub fn equalizer_layout(skin: &Skin) -> EqualizerLayout {
    let title_bar = Rect::new(0, 0, 275, skin.title_bar_height);

    let bands = std::array::from_fn(|index| {
        let x = i32::try_from(44 + index * 22).unwrap_or(0);
        Rect::new(x, 30, 18, 58)
    });

    EqualizerLayout {
        title_bar,
        menu_button: Rect::new(6, 3, 9, 9),
        buttons: crate::windows::chrome::title_buttons(),
        // The classic's on and auto buttons, at the top of the preamp
        // column.
        on_button: Rect::new(14, 18, 25, 12),
        auto_button: Rect::new(39, 18, 33, 12),
        preamp: Rect::new(8, 30, 28, 58),
        bands,
        preamp_label: Rect::new(8, 92, 28, 10),
    }
}

/// Renders the equalizer window into `canvas`, which must be [`EQ_WINDOW_SIZE`] times
/// `scale`.
pub fn render_equalizer(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
    shaded: bool,
) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_equalizer(canvas, model, skin, shaded);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_equalizer(&mut scaled, model, skin, shaded);
}

/// Draws the window at logical scale.
fn draw_equalizer(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin, shaded: bool) {
    let layout = equalizer_layout(skin.palette);
    canvas.clear(skin.palette.background);
    draw_backdrop(canvas, skin);
    if let Some(background) = skin.sprite("eqmain.bmp") {
        canvas.blit(
            &background,
            Rect::new(
                0,
                0,
                i32::try_from(background.width).unwrap_or(i32::MAX),
                i32::try_from(background.height).unwrap_or(i32::MAX),
            ),
        );
    }

    canvas.fill_rect(layout.title_bar, skin.palette.title_bar);
    draw_centred_text(
        canvas,
        layout.title_bar,
        current(StringId::EqualizerTitle),
        skin.palette.title_text,
    );

    // The on button shows whether the equalizer is in the chain.
    draw_eq_on_button(canvas, skin, &layout.on_button, model.eq.enabled);
    // The auto button picks a preset, which rustamp has none of.
    draw_eq_auto_button(canvas, skin, &layout.auto_button);

    crate::windows::chrome::draw_title_buttons(canvas, skin, &layout.buttons, shaded, None);

    draw_vertical_slider(
        canvas,
        layout.preamp,
        fraction_from_db(model.eq.preamp_db),
        skin.palette,
    );
    for (index, rect) in layout.bands.iter().enumerate() {
        draw_vertical_slider(
            canvas,
            *rect,
            fraction_from_db(model.eq.bands_db[index]),
            skin.palette,
        );
    }

    canvas.draw_text(
        layout.preamp_label.x,
        layout.preamp_label.y,
        current(StringId::EqualizerPreamp),
        skin.palette.dim_text,
        1,
    );

    if let Some(shape) = skin.mask("eq") {
        canvas.apply_shape(&shape);
    }
}

/// Draws the equalizer's on button.
///
/// The classic draws it from its own `eqmain.bmp`, and the skin's own
/// button is used when the skin has none.
fn draw_eq_on_button(canvas: &mut impl Canvas, skin: &ActiveSkin, rect: &Rect, enabled: bool) {
    if let Some(art) = skin.cut("eqmain.bmp", if enabled { 69 } else { 10 }, 119, 25, 12) {
        canvas.blit(&art, *rect);
        return;
    }
    canvas.fill_rect(
        *rect,
        if enabled {
            skin.palette.toggle_on
        } else {
            skin.palette.button
        },
    );
    draw_centred_text(canvas, *rect, "ON", skin.palette.button_text);
}

/// Draws the equalizer's auto button.
///
/// Rustamp has no presets, so the button is drawn as the classic's does
/// when the preset list is empty.
fn draw_eq_auto_button(canvas: &mut impl Canvas, skin: &ActiveSkin, rect: &Rect) {
    if let Some(art) = skin.cut("eqmain.bmp", 35, 119, 33, 12) {
        canvas.blit(&art, *rect);
        return;
    }
    canvas.fill_rect(*rect, skin.palette.button);
    draw_centred_text(canvas, *rect, "AUTO", skin.palette.button_text);
}

/// Returns the part of the equalizer window at `(x, y)`, in logical pixels.
#[must_use]
pub fn equalizer_hit_test(x: i32, y: i32, skin: &Skin) -> Option<HitTarget> {
    let layout = equalizer_layout(skin);

    if let Some(button) = crate::windows::chrome::title_button_at(&layout.buttons, x, y) {
        return Some(button);
    }
    if layout.menu_button.contains(x, y) {
        return Some(HitTarget::MenuButton);
    }
    if layout.title_bar.contains(x, y) {
        return Some(HitTarget::TitleBar);
    }
    if layout.on_button.contains(x, y) {
        return Some(HitTarget::EqOn);
    }
    if layout.auto_button.contains(x, y) {
        return Some(HitTarget::EqAuto);
    }
    if layout.preamp.contains(x, y) {
        return Some(HitTarget::EqPreamp);
    }

    for (index, rect) in layout.bands.iter().enumerate() {
        if rect.contains(x, y) {
            return Some(HitTarget::EqBand(index));
        }
    }

    None
}

/// Returns the action a click on `target` at `y` produces.
#[must_use]
pub fn equalizer_action(target: HitTarget, _x: i32, y: i32, skin: &Skin) -> Option<UiAction> {
    let layout = equalizer_layout(skin);

    match target {
        HitTarget::EqPreamp => {
            let fraction = vertical_fraction_at(layout.preamp, y);
            Some(UiAction::SetEqPreamp(fraction_to_db(fraction)))
        }
        HitTarget::EqBand(index) if index < layout.bands.len() => {
            let rect = layout.bands[index];
            let fraction = vertical_fraction_at(rect, y);
            Some(UiAction::SetEqBand(index, fraction_to_db(fraction)))
        }
        HitTarget::EqOn => Some(UiAction::ToggleEq),
        // Rustamp has no presets, so the auto button does nothing, like the
        // rest of the parts that are not there.
        _ => None,
    }
}

/// Converts a decibel gain into a `0.0..=1.0` slider fraction.
fn fraction_from_db(db: f32) -> f32 {
    (db.clamp(-EQ_MAX_DB, EQ_MAX_DB) + EQ_MAX_DB) / (2.0 * EQ_MAX_DB)
}

/// Converts a `0.0..=1.0` slider fraction into decibels.
fn fraction_to_db(fraction: f32) -> f32 {
    (fraction.clamp(0.0, 1.0) * 2.0 - 1.0) * EQ_MAX_DB
}

/// Returns the fraction of `rect` that `y` falls at, `1.0` at the top.
fn vertical_fraction_at(rect: Rect, y: i32) -> f32 {
    let span = (rect.height - 1).max(1) as f32;
    let offset = rect.bottom() - 1 - y;
    (offset as f32 / span).clamp(0.0, 1.0)
}
