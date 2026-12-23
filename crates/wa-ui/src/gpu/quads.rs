//! CPU-side quad recording for the GPU canvas.
//!
//! [`QuadBatch`] collects draw calls as [`Quad`] records. Solid quads carry
//! only a [`Color`]; sprite quads carry atlas UVs into a shared [`Atlas`]
//! (see [`super::atlas`]). The GPU canvas expands the batch into vertex
//! buffers at render time.

use crate::canvas::{Color, Rect, Sprite};
use crate::gpu::atlas::{Atlas, hash_sprite};

/// A single draw: a rectangle in canvas pixel space, either a solid colour
/// (`uv` is `None`) or a textured region (`uv` is `(sx, sy, sw, sh)` in
/// atlas pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quad {
    /// Left edge in canvas pixels.
    pub x: i32,
    /// Top edge in canvas pixels.
    pub y: i32,
    /// Width in canvas pixels.
    pub w: u32,
    /// Height in canvas pixels.
    pub h: u32,
    /// Atlas region `(sx, sy, sw, sh)` for textured quads, `None` for solid.
    /// Valid only until the atlas next grows; call
    /// [`QuadBatch::resolve_uvs`] after recording to refresh it.
    pub uv: Option<(u32, u32, u32, u32)>,
    /// Content hash of the textured sprite, so `uv` can be re-resolved
    /// after an atlas growth re-packs every entry. `None` for solid quads.
    pub sprite_hash: Option<u64>,
    /// The quad colour; for textured quads this is the modulation colour.
    pub color: Color,
}

/// An ordered list of recorded [`Quad`]s for one frame.
#[derive(Debug, Default)]
pub struct QuadBatch {
    quads: Vec<Quad>,
}

impl QuadBatch {
    /// Creates an empty batch.
    pub fn new() -> Self {
        Self { quads: Vec::new() }
    }

    /// Records a solid-colour rectangle. Empty rectangles are dropped.
    pub fn record_rect(&mut self, rect: Rect, color: Color) {
        if rect.width <= 0 || rect.height <= 0 {
            return;
        }
        self.quads.push(Quad {
            x: rect.x,
            y: rect.y,
            w: u32::try_from(rect.width).unwrap_or(0),
            h: u32::try_from(rect.height).unwrap_or(0),
            uv: None,
            sprite_hash: None,
            color,
        });
    }

    /// Records `source` at `dest`, inserting the sprite into `atlas`.
    /// Returns the atlas rect, or `None` when the sprite does not fit the
    /// atlas even at its maximum size (the quad is then not recorded).
    pub fn record_sprite(
        &mut self,
        source: &Sprite,
        dest: Rect,
        atlas: &mut Atlas,
    ) -> Option<Rect> {
        let atlas_rect = atlas.insert(source)?;
        if dest.width > 0 && dest.height > 0 {
            self.quads.push(Quad {
                x: dest.x,
                y: dest.y,
                w: u32::try_from(dest.width).unwrap_or(0),
                h: u32::try_from(dest.height).unwrap_or(0),
                uv: Some((
                    u32::try_from(atlas_rect.x).unwrap_or(0),
                    u32::try_from(atlas_rect.y).unwrap_or(0),
                    u32::try_from(atlas_rect.width).unwrap_or(0),
                    u32::try_from(atlas_rect.height).unwrap_or(0),
                )),
                sprite_hash: Some(hash_sprite(source)),
                color: Color::rgba(255, 255, 255, 255),
            });
        }
        Some(atlas_rect)
    }

    /// Re-resolves every textured quad's `uv` against the atlas's current
    /// packing. Must be called after all recording, before the batch is
    /// expanded into vertices: an atlas growth during recording re-packs
    /// every entry, invalidating the `uv` recorded at insert time.
    pub fn resolve_uvs(&mut self, atlas: &Atlas) {
        for quad in &mut self.quads {
            if let Some(hash) = quad.sprite_hash
                && let Some(rect) = atlas.rect_for_hash(hash)
            {
                quad.uv = Some((
                    u32::try_from(rect.x).unwrap_or(0),
                    u32::try_from(rect.y).unwrap_or(0),
                    u32::try_from(rect.width).unwrap_or(0),
                    u32::try_from(rect.height).unwrap_or(0),
                ));
            }
        }
    }

    /// Records `text` in the built-in 8×8 bitmap font, one quad per set
    /// pixel, matching [`crate::SoftwareCanvas`]'s `draw_text`.
    pub fn record_text(&mut self, text: &str, x: i32, y: i32, color: Color, scale: u32) {
        let scale = i32::try_from(scale.max(1)).unwrap_or(1);
        let mut pen = x;
        for character in text.chars() {
            let glyph = crate::font::glyph(character);
            for (row, bits) in glyph.iter().enumerate() {
                for column in 0..8_i32 {
                    if bits & (1 << column) != 0 {
                        self.record_rect(
                            Rect::new(
                                pen + column * scale,
                                y + i32::try_from(row).unwrap_or(0) * scale,
                                scale,
                                scale,
                            ),
                            color,
                        );
                    }
                }
            }
            pen = pen.saturating_add(8 * scale);
        }
    }

    /// The recorded quads, in draw order.
    pub fn quads(&self) -> &[Quad] {
        &self.quads
    }

    /// Drops all recorded quads.
    pub fn clear(&mut self) {
        self.quads.clear();
    }
}
