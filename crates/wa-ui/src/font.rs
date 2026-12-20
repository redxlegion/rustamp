//! The built-in bitmap font.
//!
//! Until skins arrive in Milestone 5 the interface renders text with an 8×8 monospace
//! bitmap font. Glyph rows are bytes whose least significant bit is the leftmost pixel.

use font8x8::legacy::BASIC_LEGACY;

/// Glyph cell width and height in pixels.
pub const GLYPH_SIZE: u32 = 8;

/// Returns the 8×8 glyph for `character`, falling back to `?` outside ASCII.
#[must_use]
pub fn glyph(character: char) -> [u8; 8] {
    let index = usize::try_from(u32::from(character)).unwrap_or(usize::MAX);
    BASIC_LEGACY
        .get(index)
        .copied()
        .unwrap_or_else(|| BASIC_LEGACY[usize::from(b'?')])
}
