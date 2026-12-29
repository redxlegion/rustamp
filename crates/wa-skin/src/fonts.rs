//! Sprite fonts cut from classic skin BMPs.
//!
//! Classic skins store fonts as sheets of fixed-size glyph cells. The cell
//! geometry and character-to-cell mapping follow upstream's `draw.cpp`
//! `getXYfromChar`: letters and symbols occupy fixed cells in three rows of
//! 31 cells each for `text.bmp`, and digits occupy the first row of
//! `numbers.bmp` / `nums_ex.bmp` (9×13 cells, 12 cells per row). `gen.bmp`
//! and `genex.bmp` use variable-width glyphs scanned at runtime upstream, so
//! they have no fixed grid and [`FontKind::Gen`] / [`FontKind::GenEx`] fonts
//! are not extracted.

use crate::Bitmap;

/// A classic sprite font sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontKind {
    /// `text.bmp`: 5×6 glyphs, 31 cells per row, three rows.
    Text,
    /// `numbers.bmp`: 9×13 glyphs, 12 cells per row, one row.
    Numbers,
    /// `nums_ex.bmp`: the extended numbers sheet, same grid as [`Numbers`](FontKind::Numbers).
    NumbersEx,
    /// `gen.bmp`: variable-width glyphs; no fixed grid.
    Gen,
    /// `genex.bmp`: variable-width glyphs; no fixed grid.
    GenEx,
}

/// Cell geometry of a font sheet: `(glyph_width, glyph_height, cells_per_row,
/// first_char)`. `first_char` is the character at cell 0 of row 0.
///
/// Returns `(0, 0, 0, 0)` for [`FontKind::Gen`] and [`FontKind::GenEx`], whose
/// glyphs are variable-width upstream and have no fixed grid.
#[must_use]
pub fn glyph_grid(kind: FontKind) -> (u32, u32, u32, u32) {
    match kind {
        FontKind::Text => (5, 6, 31, 65),
        FontKind::Numbers | FontKind::NumbersEx => (9, 13, 12, 48),
        FontKind::Gen | FontKind::GenEx => (0, 0, 0, 0),
    }
}

/// A font sheet cut into individual glyph bitmaps, row-major over the sheet
/// grid: `glyphs[row * cells_per_row + column]`.
#[derive(Debug, Clone)]
pub struct SpriteFont {
    /// The kind of sheet this font was cut from.
    pub kind: FontKind,
    /// Glyph bitmaps in row-major sheet order.
    pub glyphs: Vec<Bitmap>,
}

impl SpriteFont {
    /// The glyph bitmap for `ch`, or `None` when `ch` has no cell in this
    /// font's mapping.
    #[must_use]
    pub fn glyph(&self, ch: char) -> Option<&Bitmap> {
        let (column, row) = cell_for(self.kind, ch)?;
        let (_, _, cells_per_row, _) = glyph_grid(self.kind);
        let index = usize::try_from(row)
            .ok()?
            .checked_mul(usize::try_from(cells_per_row).ok()?)?
            .checked_add(usize::try_from(column).ok()?)?;
        self.glyphs.get(index)
    }
}

fn cell_for(kind: FontKind, ch: char) -> Option<(u32, u32)> {
    match kind {
        FontKind::Text => text_cell(ch),
        FontKind::Numbers | FontKind::NumbersEx => numbers_cell(ch),
        FontKind::Gen | FontKind::GenEx => None,
    }
}

/// Character-to-cell mapping for `text.bmp`, mirroring upstream
/// `getXYfromChar`: row 0 holds letters (case-insensitive) plus `"` and `@`
/// and the space cell; row 1 holds digits and punctuation; row 2 holds the
/// accented characters and `?`/`*` (not representable here, so only the two
/// ASCII entries are mapped).
fn text_cell(ch: char) -> Option<(u32, u32)> {
    match ch {
        'A'..='Z' | 'a'..='z' => Some((ch.to_ascii_uppercase() as u32 - 'A' as u32, 0)),
        '0'..='9' => Some((ch as u32 - '0' as u32, 1)),
        '\u{1}' => Some((10, 1)),
        '.' => Some((11, 1)),
        ':' => Some((12, 1)),
        '(' => Some((13, 1)),
        ')' => Some((14, 1)),
        '-' => Some((15, 1)),
        '\'' | '`' => Some((16, 1)),
        '!' => Some((17, 1)),
        '_' => Some((18, 1)),
        '+' => Some((19, 1)),
        '\\' => Some((20, 1)),
        '/' => Some((21, 1)),
        '[' | '{' | '<' => Some((22, 1)),
        ']' | '}' | '>' => Some((23, 1)),
        '~' | '^' => Some((24, 1)),
        '&' => Some((25, 1)),
        '%' => Some((26, 1)),
        ',' => Some((27, 1)),
        '=' => Some((28, 1)),
        '$' => Some((29, 1)),
        '#' => Some((30, 1)),
        '?' => Some((3, 2)),
        '*' => Some((4, 2)),
        '"' => Some((26, 0)),
        '@' => Some((27, 0)),
        ' ' => Some((30, 0)),
        _ => None,
    }
}

fn numbers_cell(ch: char) -> Option<(u32, u32)> {
    match ch {
        '0'..='9' => Some((ch as u32 - '0' as u32, 0)),
        '-' => Some((10, 0)),
        _ => None,
    }
}

/// Cut `sprite` into a [`SpriteFont`] of `kind`. Returns `None` when the
/// sheet has no fixed grid (`Gen`/`GenEx`) or is too small to contain the
/// full grid.
pub(crate) fn extract_font(sprite: &Bitmap, kind: FontKind) -> Option<SpriteFont> {
    let (glyph_w, glyph_h, cells_per_row, _) = glyph_grid(kind);
    if glyph_w == 0 {
        return None;
    }
    let rows: u32 = match kind {
        FontKind::Text => 3,
        FontKind::Numbers | FontKind::NumbersEx => 1,
        FontKind::Gen | FontKind::GenEx => return None,
    };
    if sprite.width < cells_per_row.checked_mul(glyph_w)?
        || sprite.height < rows.checked_mul(glyph_h)?
    {
        return None;
    }
    // The sheet's top-left pixel is the background the classic draws the
    // glyphs over, so it is left transparent here: the glyphs then sit on the
    // window they are drawn in, the way the classic's own text does.
    let background = sprite.pixel(0, 0);
    let mut glyphs = Vec::new();
    for row in 0..rows {
        for column in 0..cells_per_row {
            let mut glyph = sprite.cut(column * glyph_w, row * glyph_h, glyph_w, glyph_h)?;
            for pixel in &mut glyph.pixels {
                if Some(*pixel) == background {
                    pixel.a = 0;
                }
            }
            glyphs.push(glyph);
        }
    }
    Some(SpriteFont { kind, glyphs })
}
