//! Integer scaling for high-density displays.

use crate::canvas::{Canvas, Color, Rect, Sprite};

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
        if source.width == 0 || source.height == 0 {
            return;
        }
        // Sprites are small and blits are rare, so scaling pixel by pixel avoids
        // allocating a scaled copy on every frame.
        let width = i32::try_from(source.width).unwrap_or(0);
        for (index, colour) in source.pixels.iter().enumerate() {
            if colour.a == 0 {
                continue;
            }

            let offset = i32::try_from(index).unwrap_or(0);
            let pixel = Rect::new(dest.x + offset % width, dest.y + offset / width, 1, 1);
            if colour.a == 255 {
                self.canvas.fill_rect(self.scale_rect(pixel), *colour);
            } else {
                self.canvas.blend_rect(self.scale_rect(pixel), *colour);
            }
        }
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
}
