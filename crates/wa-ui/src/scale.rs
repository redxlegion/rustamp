//! Integer scaling for high-density displays.

use crate::canvas::{Canvas, Color, Rect, Shape, Sprite};

/// Draws into a canvas at an integer scale.
///
/// Every coordinate and size is multiplied by the scale, so callers keep working in
/// logical pixels while the surface stays crisp.
#[derive(Debug)]
pub struct ScaledCanvas<'a, C> {
    canvas: &'a mut C,
    scale: u32,
}

impl<'a, C: Canvas> ScaledCanvas<'a, C> {
    /// Wraps `canvas`, multiplying everything drawn by `scale`.
    pub fn new(canvas: &'a mut C, scale: u32) -> Self {
        Self {
            canvas,
            scale: scale.max(1),
        }
    }

    /// Returns the scale factor.
    #[must_use]
    pub const fn scale(&self) -> u32 {
        self.scale
    }

    fn scale_rect(&self, rect: Rect) -> Rect {
        let scale = i32::try_from(self.scale).unwrap_or(1);
        Rect::new(
            rect.x * scale,
            rect.y * scale,
            rect.width * scale,
            rect.height * scale,
        )
    }
}

impl<C: Canvas> Canvas for ScaledCanvas<'_, C> {
    fn size(&self) -> (u32, u32) {
        let (width, height) = self.canvas.size();
        (width / self.scale.max(1), height / self.scale.max(1))
    }

    fn clear(&mut self, color: Color) {
        self.canvas.clear(color);
    }

    fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.canvas.fill_rect(self.scale_rect(rect), color);
    }

    fn blend_rect(&mut self, rect: Rect, color: Color) {
        self.canvas.blend_rect(self.scale_rect(rect), color);
    }

    fn blit(&mut self, source: &Sprite, dest: Rect) {
        if source.width == 0 || source.height == 0 || dest.width <= 0 || dest.height <= 0 {
            return;
        }
        // Scale the sprite once (nearest neighbour) to the *physical* dest
        // size, then blit once: the inner canvas receives a single `blit`
        // call, so a GPU backend can upload the sprite once instead of once
        // per pixel. The inner `blit` maps source pixels 1:1, so scaling to
        // the logical size would leave the rest of the physical dest blank.
        let factor = i32::try_from(self.scale).unwrap_or(1);
        let scaled = scale_sprite(
            source,
            dest.width.saturating_mul(factor),
            dest.height.saturating_mul(factor),
        );
        self.canvas.blit(&scaled, self.scale_rect(dest));
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32) {
        let factor = i32::try_from(self.scale).unwrap_or(1);
        self.canvas.draw_text(
            x * factor,
            y * factor,
            text,
            color,
            scale.max(1).saturating_mul(self.scale),
        );
    }

    fn clear_transparent(&mut self) {
        self.canvas.clear_transparent();
    }

    fn apply_shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Mask(mask) => {
                let (width, height) = self.canvas.size();
                let expanded = expand_mask(
                    mask,
                    width / self.scale.max(1),
                    height / self.scale.max(1),
                    self.scale,
                );
                self.canvas.apply_shape(&Shape::Mask(expanded));
            }
            _ => self.canvas.apply_shape(shape),
        }
    }
}

/// Nearest-neighbour scaling of a sprite to `width` x `height` pixels.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn scale_sprite(source: &Sprite, width: i32, height: i32) -> Sprite {
    let width = usize::try_from(width.max(1)).unwrap_or(1);
    let height = usize::try_from(height.max(1)).unwrap_or(1);
    let mut pixels = Vec::with_capacity(width * height);
    for dy in 0..height {
        for dx in 0..width {
            let sx = (dx as f32 / width as f32 * source.width as f32) as u32;
            let sy = (dy as f32 / height as f32 * source.height as f32) as u32;
            pixels.push(source.pixel(sx, sy).unwrap_or(Color::rgba(0, 0, 0, 0)));
        }
    }
    Sprite {
        width: width as u32,
        height: height as u32,
        pixels,
    }
}

/// Expands a logical-resolution mask by `factor` in each direction.
fn expand_mask(mask: &[bool], width: u32, height: u32, factor: u32) -> Vec<bool> {
    let width = usize::try_from(width).unwrap_or(0);
    let height = usize::try_from(height).unwrap_or(0);
    let factor = usize::try_from(factor).unwrap_or(1).max(1);
    let mut expanded = Vec::with_capacity(width * factor * height * factor);
    for y in 0..height * factor {
        for x in 0..width * factor {
            expanded.push(
                mask.get((y / factor) * width + x / factor)
                    .copied()
                    .unwrap_or(false),
            );
        }
    }
    expanded
}
