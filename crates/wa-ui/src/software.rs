//! CPU rasteriser: the canvas backend used for tests, snapshots and window presentation.

use crate::canvas::{Canvas, Color, Rect, Shape, Sprite, pixel_count};

/// An RGBA8 framebuffer drawn by the CPU.
///
/// Every operation clips to the surface, so callers may pass rectangles that extend past
/// the edges without checking first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareCanvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl SoftwareCanvas {
    /// Creates a transparent canvas.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0_u8; pixel_count(width, height).saturating_mul(4)],
        }
    }

    /// Width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The framebuffer as tightly packed RGBA8 bytes.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Returns the pixel at `(x, y)`, or `None` when it is outside the canvas.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<Color> {
        let index = self.index(x, y)?;
        let bytes = self.pixels.get(index..index + 4)?;
        Some(Color {
            r: bytes[0],
            g: bytes[1],
            b: bytes[2],
            a: bytes[3],
        })
    }

    /// Returns a copy scaled by an integer factor, duplicating pixels.
    ///
    /// A factor of `0` produces an empty canvas.
    #[must_use]
    pub fn scale(&self, factor: u32) -> Self {
        if factor == 0 {
            return Self::new(0, 0);
        }

        let mut scaled = Self::new(
            self.width.saturating_mul(factor),
            self.height.saturating_mul(factor),
        );
        for y in 0..scaled.height {
            for x in 0..scaled.width {
                let source = self.pixel(x / factor, y / factor).unwrap_or_default();
                scaled.set_pixel(x, y, source);
            }
        }

        scaled
    }

    /// Byte offset of a pixel, or `None` when it is outside the canvas.
    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }

        let row = usize::try_from(y)
            .ok()?
            .checked_mul(usize::try_from(self.width).ok()?)?;
        Some(row.checked_add(usize::try_from(x).ok()?)? * 4)
    }

    fn set_pixel(&mut self, x: u32, y: u32, color: Color) {
        if let Some(index) = self.index(x, y)
            && let Some(bytes) = self.pixels.get_mut(index..index + 4)
        {
            bytes[0] = color.r;
            bytes[1] = color.g;
            bytes[2] = color.b;
            bytes[3] = color.a;
        }
    }

    /// Blends `color` over the pixel at `(x, y)`; fully opaque colours replace it.
    fn blend_pixel(&mut self, x: u32, y: u32, color: Color) {
        let Some(index) = self.index(x, y) else {
            return;
        };
        let Some(bytes) = self.pixels.get_mut(index..index + 4) else {
            return;
        };

        if color.a == 255 {
            bytes[0] = color.r;
            bytes[1] = color.g;
            bytes[2] = color.b;
            bytes[3] = 255;
            return;
        }

        let alpha = u32::from(color.a);
        let inverse = 255 - alpha;
        for (channel, source) in [color.r, color.g, color.b].into_iter().enumerate() {
            let blended =
                (u32::from(source) * alpha + u32::from(bytes[channel]) * inverse + 127) / 255;
            bytes[channel] = u8::try_from(blended).unwrap_or(u8::MAX);
        }
        bytes[3] = 255;
    }

    /// Clips a rectangle to the surface.
    fn clip(&self, rect: Rect) -> Option<Rect> {
        let bounds = Rect::new(
            0,
            0,
            i32::try_from(self.width).unwrap_or(i32::MAX),
            i32::try_from(self.height).unwrap_or(i32::MAX),
        );
        rect.intersect(&bounds)
    }
}

impl SoftwareCanvas {
    fn apply_ellipse(&mut self) {
        let (width, height) = (self.width, self.height);
        if width == 0 || height == 0 {
            return;
        }
        let cx = width as f32 / 2.0;
        let cy = height as f32 / 2.0;
        let rx = cx;
        let ry = cy;
        for y in 0..height {
            for x in 0..width {
                let dx = (x as f32 + 0.5 - cx) / rx;
                let dy = (y as f32 + 0.5 - cy) / ry;
                if dx * dx + dy * dy > 1.0
                    && let Some(index) = self.index(x, y)
                {
                    self.pixels[index..index + 4].fill(0);
                }
            }
        }
    }

    fn apply_mask(&mut self, mask: &[bool]) {
        let (width, height) = (self.width, self.height);
        for y in 0..height {
            for x in 0..width {
                let index = usize::try_from(y).unwrap_or(0) * usize::try_from(width).unwrap_or(0)
                    + usize::try_from(x).unwrap_or(0);
                if !mask.get(index).copied().unwrap_or(false)
                    && let Some(byte_index) = self.index(x, y)
                {
                    self.pixels[byte_index..byte_index + 4].fill(0);
                }
            }
        }
    }
}

impl Canvas for SoftwareCanvas {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn clear(&mut self, color: Color) {
        for bytes in self.pixels.as_chunks_mut::<4>().0 {
            bytes[0] = color.r;
            bytes[1] = color.g;
            bytes[2] = color.b;
            bytes[3] = 255;
        }
    }

    fn fill_rect(&mut self, rect: Rect, color: Color) {
        let Some(area) = self.clip(rect) else {
            return;
        };

        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                self.set_pixel(
                    u32::try_from(x).unwrap_or(0),
                    u32::try_from(y).unwrap_or(0),
                    Color { a: 255, ..color },
                );
            }
        }
    }

    fn blend_rect(&mut self, rect: Rect, color: Color) {
        let Some(area) = self.clip(rect) else {
            return;
        };

        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                self.blend_pixel(
                    u32::try_from(x).unwrap_or(0),
                    u32::try_from(y).unwrap_or(0),
                    color,
                );
            }
        }
    }

    fn blit(&mut self, source: &Sprite, dest: Rect) {
        let Some(area) = self.clip(dest) else {
            return;
        };

        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let source_x = u32::try_from(x - dest.x).unwrap_or(u32::MAX);
                let source_y = u32::try_from(y - dest.y).unwrap_or(u32::MAX);
                if let Some(color) = source.pixel(source_x, source_y)
                    && color.a > 0
                {
                    self.blend_pixel(
                        u32::try_from(x).unwrap_or(0),
                        u32::try_from(y).unwrap_or(0),
                        color,
                    );
                }
            }
        }
    }

    fn clear_transparent(&mut self) {
        self.pixels.fill(0);
    }

    fn apply_shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Rect => {}
            Shape::Ellipse => self.apply_ellipse(),
            Shape::Mask(mask) => self.apply_mask(mask),
        }
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32) {
        let scale = i32::try_from(scale.max(1)).unwrap_or(1);
        let mut pen = x;

        for character in text.chars() {
            let glyph = crate::font::glyph(character);
            for (row, bits) in glyph.iter().enumerate() {
                for column in 0..8_i32 {
                    if bits & (1 << column) != 0 {
                        let row = i32::try_from(row).unwrap_or(0);
                        self.fill_rect(
                            Rect::new(pen + column * scale, y + row * scale, scale, scale),
                            color,
                        );
                    }
                }
            }
            pen = pen.saturating_add(8 * scale);
        }
    }
}
