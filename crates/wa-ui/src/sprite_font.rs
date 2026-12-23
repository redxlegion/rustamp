//! Drawing with classic-skin sprite fonts: a [`SpriteFont`] is cut from a
//! skin bitmap into one glyph [`Bitmap`] per cell, and text is drawn one
//! glyph at a time, advancing horizontally by the glyph width.

use wa_skin::{Bitmap, SpriteFont};

use crate::canvas::{Canvas, Color, Rect, Sprite};

/// Draws `text` with a sprite font at `(x, y)`, one glyph per character,
/// advancing `x` by each glyph's width.
///
/// Characters the font does not cover are skipped. The return value is the
/// number of glyphs drawn.
pub fn draw_sprite_text(
    canvas: &mut impl Canvas,
    font: &SpriteFont,
    x: i32,
    y: i32,
    text: &str,
) -> usize {
    let mut cursor = x;
    let mut drawn = 0;
    for ch in text.chars() {
        if let Some(glyph) = font.glyph(ch) {
            let sprite = sprite_from_bitmap(glyph);
            let width = i32::try_from(sprite.width).unwrap_or(i32::MAX);
            let height = i32::try_from(sprite.height).unwrap_or(i32::MAX);
            canvas.blit(&sprite, Rect::new(cursor, y, width, height));
            cursor += width;
            drawn += 1;
        }
    }
    drawn
}

/// Converts a wa-skin glyph [`Bitmap`] into a wa-ui [`Sprite`].
fn sprite_from_bitmap(bitmap: &Bitmap) -> Sprite {
    Sprite {
        width: bitmap.width,
        height: bitmap.height,
        pixels: bitmap
            .pixels
            .iter()
            .map(|pixel| Color {
                r: pixel.r,
                g: pixel.g,
                b: pixel.b,
                a: pixel.a,
            })
            .collect(),
    }
}
