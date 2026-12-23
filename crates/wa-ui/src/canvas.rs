//! Renderer-independent drawing vocabulary.

/// A straight-alpha RGBA colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel, `255` being opaque.
    pub a: u8,
}

impl Color {
    /// Opaque black.
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white.
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    /// Creates an opaque colour.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Creates a colour with an explicit alpha channel.
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Returns this colour with a different alpha channel.
    #[must_use]
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }
}

/// An axis-aligned rectangle in canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

impl Rect {
    /// Creates a rectangle.
    #[must_use]
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` when the rectangle covers no pixels.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// Right edge, exclusive.
    #[must_use]
    pub const fn right(&self) -> i32 {
        self.x + self.width
    }

    /// Bottom edge, exclusive.
    #[must_use]
    pub const fn bottom(&self) -> i32 {
        self.y + self.height
    }

    /// Returns `true` when the point lies inside the rectangle.
    #[must_use]
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// Returns the overlap with `other`, or `None` when they are disjoint.
    #[must_use]
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());

        if right <= left || bottom <= top {
            return None;
        }

        Some(Rect::new(left, top, right - left, bottom - top))
    }
}

/// A block of pixels with its own origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sprite {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major pixels.
    pub pixels: Vec<Color>,
}

impl Sprite {
    /// Creates a sprite filled with one colour.
    #[must_use]
    pub fn solid(width: u32, height: u32, color: Color) -> Self {
        Self {
            width,
            height,
            pixels: vec![color; pixel_count(width, height)],
        }
    }

    /// Creates a sprite from a per-pixel function.
    #[must_use]
    pub fn from_fn(width: u32, height: u32, pixel: impl Fn(u32, u32) -> Color) -> Self {
        let mut pixels = Vec::with_capacity(pixel_count(width, height));
        for y in 0..height {
            for x in 0..width {
                pixels.push(pixel(x, y));
            }
        }

        Self {
            width,
            height,
            pixels,
        }
    }

    /// Returns the pixel at `(x, y)`, or `None` when it is outside the sprite.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }

        self.pixels
            .get(
                usize::try_from(y)
                    .ok()?
                    .checked_mul(usize::try_from(self.width).ok()?)?
                    + usize::try_from(x).ok()?,
            )
            .copied()
    }
}

/// Number of pixels in a `width` × `height` image, saturating instead of overflowing.
pub(crate) fn pixel_count(width: u32, height: u32) -> usize {
    usize::try_from(width)
        .unwrap_or(0)
        .saturating_mul(usize::try_from(height).unwrap_or(0))
}

/// A drawing surface.
///
/// Implementations must clip: no method may write outside the surface or panic on
/// out-of-range coordinates.
pub trait Canvas {
    /// Size of the surface in pixels.
    fn size(&self) -> (u32, u32);

    /// Fills the whole surface with an opaque colour.
    fn clear(&mut self, color: Color);

    /// Fills a rectangle with an opaque colour.
    fn fill_rect(&mut self, rect: Rect, color: Color);

    /// Blends a colour over a rectangle using its alpha channel.
    fn blend_rect(&mut self, rect: Rect, color: Color);

    /// Copies a sprite into a rectangle, blending transparent pixels.
    fn blit(&mut self, source: &Sprite, dest: Rect);

    /// Draws text with the built-in bitmap font.
    fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32);

    /// Clears the whole surface to transparent.
    fn clear_transparent(&mut self);

    /// Makes every pixel outside `shape` transparent.
    ///
    /// A [`Shape::Rect`] is a no-op; [`Shape::Ellipse`] is inscribed in the
    /// surface; [`Shape::Mask`] is row-major with one entry per surface
    /// column, so a mask shorter than the surface leaves the remaining rows
    /// transparent and a longer mask is clipped.
    fn apply_shape(&mut self, shape: &Shape);
}

/// The non-rectangular outline of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// The full rectangle; applying it changes nothing.
    Rect,
    /// An ellipse inscribed in the surface.
    Ellipse,
    /// A per-pixel mask, row-major, one entry per surface column.
    Mask(Vec<bool>),
}
