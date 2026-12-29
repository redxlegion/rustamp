//! Small drawing helpers shared by the windows.

use crate::canvas::{Canvas, Color, Rect};
use crate::font::GLYPH_SIZE;
use crate::skin::Skin;

/// Returns the width of `text` in logical pixels at scale 1.
#[must_use]
pub fn text_width(text: &str) -> i32 {
    i32::try_from(text.chars().count()).unwrap_or(0) * glyph_width()
}

/// Draws text centred inside `rect`.
pub fn draw_centred_text(canvas: &mut impl Canvas, rect: Rect, text: &str, color: Color) {
    let x = rect.x + (rect.width - text_width(text)) / 2;
    let y = rect.y + (rect.height - glyph_width()) / 2;
    canvas.draw_text(x, y, text, color, 1);
}

/// Draws a button with a label, highlighted when `active`.
pub fn draw_button(canvas: &mut impl Canvas, rect: Rect, label: &str, active: bool, skin: &Skin) {
    canvas.fill_rect(
        rect,
        if active {
            skin.button_active
        } else {
            skin.button
        },
    );
    draw_centred_text(canvas, rect, label, skin.button_text);
}

/// Draws a one-pixel frame just outside `rect`.
pub fn draw_focus_ring(canvas: &mut impl Canvas, rect: Rect, color: Color) {
    let outer = Rect::new(rect.x - 1, rect.y - 1, rect.width + 2, rect.height + 2);
    canvas.fill_rect(Rect::new(outer.x, outer.y, outer.width, 1), color);
    canvas.fill_rect(
        Rect::new(outer.x, outer.bottom() - 1, outer.width, 1),
        color,
    );
    canvas.fill_rect(Rect::new(outer.x, outer.y, 1, outer.height), color);
    canvas.fill_rect(
        Rect::new(outer.right() - 1, outer.y, 1, outer.height),
        color,
    );
}

/// Draws a vertical slider with its knob at `fraction`, `1.0` at the top.
pub fn draw_vertical_slider(canvas: &mut impl Canvas, rect: Rect, fraction: f32, skin: &Skin) {
    canvas.fill_rect(rect, skin.slider_track);

    let knob_height = 6.min(rect.height).max(1);
    let span = (rect.height - knob_height).max(0);
    let offset = round_to_i32(span as f32 * fraction.clamp(0.0, 1.0));
    let knob_y = rect.bottom() - knob_height - offset;

    canvas.fill_rect(
        Rect::new(rect.x, knob_y, rect.width, knob_height),
        skin.slider_knob,
    );
}

/// Number of bands the classic analyser groups into one bar.
///
/// The classic averages four neighbouring bands and draws one bar for the
/// group, so a bar shows the energy around a frequency rather than a single
/// bin's peak.
pub const CLASSIC_BAR_GROUP: usize = 4;

/// Groups `bands` the way the classic analyser does: every four bands become
/// one bar, at the average of the four.
#[must_use]
pub fn grouped_bands(bands: &[f32]) -> Vec<f32> {
    bands
        .chunks(CLASSIC_BAR_GROUP)
        .map(|group| {
            let sum: f32 = group.iter().copied().sum();
            sum / group.len() as f32
        })
        .collect()
}

/// The height of the classic's analyser, in rows.
///
/// The classic draws sixteen rows and clamps the band value to fifteen of
/// them, so a band that carries any decent signal reaches the top.
const ANALYSER_ROWS: f32 = 16.0;

/// The highest row the classic's analyser fills.
const ANALYSER_TOP_ROW: f32 = 15.0;

/// The part of the analyser's height that a band level fills.
///
/// The level is a fraction of the band's value, which the classic keeps
/// between zero and 255; it is clamped to fifteen of the analyser's sixteen
/// rows, the way the classic clamps it.
#[must_use]
pub fn analyser_fraction(level: f32) -> f32 {
    (level.clamp(0.0, 1.0) * 255.0).min(ANALYSER_TOP_ROW) / ANALYSER_ROWS
}

/// Draws spectrum bars inside `rect`, one column per band value.
pub fn draw_visualizer_bands(canvas: &mut impl Canvas, rect: Rect, bands: &[f32], skin: &Skin) {
    if bands.is_empty() || rect.width <= 0 || rect.height <= 0 {
        return;
    }

    let count = i32::try_from(bands.len()).unwrap_or(1).max(1);
    let column_width = (rect.width / count).max(1);

    for (index, level) in bands.iter().enumerate() {
        let height = round_to_i32(rect.height as f32 * analyser_fraction(*level));
        if height <= 0 {
            continue;
        }

        let offset = i32::try_from(index).unwrap_or(0) * column_width;
        if offset >= rect.width {
            break;
        }

        canvas.fill_rect(
            Rect::new(
                rect.x + offset,
                rect.bottom() - height,
                column_width.min(rect.width - offset),
                height,
            ),
            skin.visualizer_bar,
        );
    }
}

/// Draws spectrum bars inside `rect`, cycling through `colors` by column.
///
/// Used with a classic skin's `viscolor.txt` palette; an empty `colors`
/// slice draws no bars.
pub fn draw_visualizer_bands_colors(
    canvas: &mut impl Canvas,
    rect: Rect,
    bands: &[f32],
    colors: &[Color],
) {
    if bands.is_empty() || colors.is_empty() || rect.width <= 0 || rect.height <= 0 {
        return;
    }

    let count = i32::try_from(bands.len()).unwrap_or(1).max(1);
    let column_width = (rect.width / count).max(1);

    for (index, level) in bands.iter().enumerate() {
        let height = round_to_i32(rect.height as f32 * analyser_fraction(*level));
        if height <= 0 {
            continue;
        }

        let offset = i32::try_from(index).unwrap_or(0) * column_width;
        if offset >= rect.width {
            break;
        }

        canvas.fill_rect(
            Rect::new(
                rect.x + offset,
                rect.bottom() - height,
                column_width.min(rect.width - offset),
                height,
            ),
            colors[index % colors.len()],
        );
    }
}

/// Draws a horizontal slider with its knob at `fraction`.
pub fn draw_slider(canvas: &mut impl Canvas, rect: Rect, fraction: f32, skin: &Skin) {
    canvas.fill_rect(rect, skin.slider_track);

    let knob_width = 6.min(rect.width).max(1);
    let span = (rect.width - knob_width).max(0);
    let knob_x = rect.x + round_to_i32(span as f32 * fraction.clamp(0.0, 1.0));

    canvas.fill_rect(
        Rect::new(knob_x, rect.y, knob_width, rect.height),
        skin.slider_knob,
    );
}

/// Draws a toggle with a label, filled when `on`.
pub fn draw_toggle(canvas: &mut impl Canvas, rect: Rect, label: &str, on: bool, skin: &Skin) {
    canvas.fill_rect(rect, if on { skin.toggle_on } else { skin.toggle_off });
    draw_centred_text(canvas, rect, label, skin.button_text);
}

/// Draws `text` scrolled by `offset` characters, repeating so it wraps.
pub fn draw_marquee(canvas: &mut impl Canvas, rect: Rect, text: &str, offset: usize, color: Color) {
    let visible = visible_characters(rect);
    if visible == 0 {
        return;
    }

    // The separator keeps the repeated text readable when it wraps.
    let mut characters: Vec<char> = text.chars().collect();
    characters.extend("   ".chars());
    if characters.is_empty() {
        return;
    }

    let start = offset % characters.len();
    let window: String = (0..visible)
        .map(|index| characters[(start + index) % characters.len()])
        .collect();
    let y = rect.y + (rect.height - glyph_width()) / 2;

    canvas.draw_text(rect.x + 2, y, &window, color, 1);
}

/// Returns the fraction of `rect` that `x` falls at, clamped to `0.0..=1.0`.
#[must_use]
pub fn fraction_at(rect: Rect, x: i32) -> f32 {
    let span = (rect.width - 1).max(1) as f32;
    let offset = (x - rect.x) as f32;
    (offset / span).clamp(0.0, 1.0)
}

/// Number of characters that fit in `rect`.
#[must_use]
pub fn visible_characters(rect: Rect) -> usize {
    let usable = rect.width - 4;
    if usable <= 0 {
        return 0;
    }

    usize::try_from(usable / glyph_width()).unwrap_or(0)
}

/// Rounds a pixel offset to the nearest integer.
///
/// The inputs are widget-sized, so the conversion cannot lose meaningful precision.
pub(crate) fn round_to_i32(value: f32) -> i32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rounded = value.round() as i32;
    rounded
}

/// Width of one glyph in logical pixels.
#[must_use]
pub const fn glyph_width() -> i32 {
    GLYPH_SIZE.cast_signed()
}
