//! Drawing with classic-skin sprite fonts: a [`SpriteFont`] is cut from a
//! skin bitmap into one glyph [`Bitmap`] per cell, and text is drawn one
//! glyph at a time, advancing horizontally by the glyph width.

use wa_skin::{Bitmap, SpriteFont};

use crate::canvas::{Canvas, Color, Rect, Sprite};

/// Draws `text` with a sprite font at `(x, y)`, one glyph per character,
/// advancing `x` by each glyph's width.
///
/// The glyphs are drawn in `colour`: the sheet holds the shape of the
/// characters, the palette holds the colour they are drawn in, the way the
/// classic draws its own text.
///
/// Characters the font does not cover are skipped. The return value is the
/// number of glyphs drawn.
pub fn draw_sprite_text(
    canvas: &mut impl Canvas,
    font: &SpriteFont,
    x: i32,
    y: i32,
    text: &str,
    colour: Color,
) -> usize {
    let mut cursor = x;
    let mut drawn = 0;
    for ch in text.chars() {
        if let Some(glyph) = font.glyph(ch) {
            let sprite = tinted(glyph, colour);
            let width = i32::try_from(sprite.width).unwrap_or(i32::MAX);
            let height = i32::try_from(sprite.height).unwrap_or(i32::MAX);
            canvas.blit(&sprite, Rect::new(cursor, y, width, height));
            cursor += width;
            drawn += 1;
        }
    }
    drawn
}

/// The width of `text` drawn with `font`, in pixels.
///
/// Characters the font does not cover are skipped, the way
/// [`draw_sprite_text`] skips them.
#[must_use]
pub fn sprite_text_width(font: &SpriteFont, text: &str) -> i32 {
    text.chars()
        .filter_map(|ch| font.glyph(ch))
        .map(|glyph| i32::try_from(glyph.width).unwrap_or(0))
        .sum()
}

/// The height of the font's glyphs, in pixels.
#[must_use]
pub fn sprite_font_height(font: &SpriteFont) -> i32 {
    font.glyph('A')
        .map_or(0, |glyph| i32::try_from(glyph.height).unwrap_or(0))
}

/// Draws `text` centred inside `rect` with a sprite font.
pub fn draw_centred_sprite_text(
    canvas: &mut impl Canvas,
    font: &SpriteFont,
    rect: Rect,
    text: &str,
    colour: Color,
) {
    let width = sprite_text_width(font, text);
    let height = sprite_font_height(font);
    let x = rect.x + (rect.width - width) / 2;
    let y = rect.y + (rect.height - height) / 2;
    draw_sprite_text(canvas, font, x, y, text, colour);
}

/// Draws `text` with its right edge at `right` and its top at `y`.
pub fn draw_right_sprite_text(
    canvas: &mut impl Canvas,
    font: &SpriteFont,
    right: i32,
    y: i32,
    text: &str,
    colour: Color,
) {
    let width = sprite_text_width(font, text);
    draw_sprite_text(canvas, font, right - width, y, text, colour);
}

/// A glyph drawn in `colour`: the sheet's shape in the palette's colour.
///
/// The sheet's background is transparent, so only the ink is painted.
fn tinted(glyph: &Bitmap, colour: Color) -> Sprite {
    Sprite {
        width: glyph.width,
        height: glyph.height,
        pixels: glyph
            .pixels
            .iter()
            .map(|pixel| Color {
                r: colour.r,
                g: colour.g,
                b: colour.b,
                a: pixel.a,
            })
            .collect(),
    }
}
