//! The skin a window renders with: built-in palette colours plus the
//! classic-skin sprites (and, later, a modern-skin backdrop) when a real
//! `.wsz` is loaded.

use std::sync::Arc;

use wa_skin::{
    Bitmap, ClassicSkin, FontKind, ModernSkin, Pixel, SpriteFont, mask_shape,
    transparency_key_pixels,
};

use crate::canvas::{Color, Shape, Sprite};
use crate::skin::Skin;

/// The active skin for rendering.
///
/// `palette` always renders (the built-in fallback); `classic` and `modern`
/// hold the loaded `.wsz` when one is available. Sprite lookups fall back
/// per asset: a missing sprite leaves the palette drawing in place.
#[derive(Debug, Clone)]
pub struct ActiveSkin {
    /// Palette colours used for built-in rendering.
    pub palette: &'static Skin,
    /// Loaded classic skin, if any.
    pub classic: Option<Arc<ClassicSkin>>,
    /// Loaded modern skin, if any.
    pub modern: Option<Arc<ModernSkin>>,
}

impl ActiveSkin {
    /// The built-in skin: palette only, no loaded sprites.
    #[must_use]
    pub const fn builtin() -> Self {
        Self {
            palette: Skin::builtin(),
            classic: None,
            modern: None,
        }
    }

    /// Builds an active skin from a loaded `.wsz` skin.
    #[must_use]
    pub fn from_skin(skin: wa_skin::Skin) -> Self {
        match skin {
            wa_skin::Skin::Classic(classic) => Self {
                palette: Skin::builtin(),
                classic: Some(Arc::new(classic)),
                modern: None,
            },
            wa_skin::Skin::Modern(modern) => Self {
                palette: Skin::builtin(),
                classic: None,
                modern: Some(Arc::new(modern)),
            },
        }
    }

    /// The loaded classic skin, if any.
    #[must_use]
    pub fn classic(&self) -> Option<&ClassicSkin> {
        self.classic.as_deref()
    }

    /// The loaded modern skin, if any.
    #[must_use]
    pub fn modern(&self) -> Option<&ModernSkin> {
        self.modern.as_deref()
    }

    /// A classic sprite by entry name, converted to a [`Sprite`], if present.
    pub fn sprite(&self, name: &str) -> Option<Sprite> {
        self.classic
            .as_deref()
            .and_then(|skin| skin.sprite(name))
            .map(sprite_from_bitmap)
    }

    /// Cuts a rectangle from a classic sprite, if present.
    pub fn cut(&self, name: &str, x: u32, y: u32, width: u32, height: u32) -> Option<Sprite> {
        self.classic
            .as_deref()
            .and_then(|skin| skin.cut(name, x, y, width, height))
            .map(|bitmap| sprite_from_bitmap(&bitmap))
    }

    /// A sprite font from the classic skin, if the source bitmap is present
    /// and large enough.
    pub fn sprite_font(&self, kind: FontKind) -> Option<SpriteFont> {
        self.classic.as_deref().and_then(|skin| skin.font(kind))
    }

    /// The classic title bar button art, when the skin has it.
    ///
    /// The classic skin's `titlebar.bmp` is 344×87: the button art sits in the
    /// first 27 columns and the title bar strip follows it. A skin with a
    /// smaller `titlebar.bmp` — the Winamp 5 default skin's plain 275×14 bar —
    /// has no button art, and the window draws the buttons with the palette.
    pub fn title_bar_art(&self) -> Option<TitleBarArt> {
        // The classic title bar is 344 wide and 87 high. The shade strip
        // (column 27, row 42) and the mini slider's art (row 36) need the
        // room, so a smaller one has no button art to cut.
        let bitmap = self.classic.as_deref()?.sprite("titlebar.bmp")?;
        if bitmap.width < 302 || bitmap.height < 44 {
            return None;
        }
        let icon = self.cut("titlebar.bmp", 0, 0, 9, 9)?;
        let icon_pressed = self.cut("titlebar.bmp", 0, 9, 9, 9)?;
        let minimize = self.cut("titlebar.bmp", 9, 0, 9, 9)?;
        let minimize_pressed = self.cut("titlebar.bmp", 9, 9, 9, 9)?;
        let shade = self.cut("titlebar.bmp", 0, 18, 9, 9)?;
        let shade_pressed = self.cut("titlebar.bmp", 9, 18, 9, 9)?;
        let shade_shaded = self.cut("titlebar.bmp", 0, 27, 9, 9)?;
        let shade_shaded_pressed = self.cut("titlebar.bmp", 9, 27, 9, 9)?;
        let close = self.cut("titlebar.bmp", 18, 0, 9, 9)?;
        let close_pressed = self.cut("titlebar.bmp", 18, 9, 9, 9)?;
        Some(TitleBarArt {
            icon,
            icon_pressed,
            minimize,
            minimize_pressed,
            shade,
            shade_pressed,
            shade_shaded,
            shade_shaded_pressed,
            close,
            close_pressed,
        })
    }

    /// The classic 275×14 title bar strip, when the skin has it.
    ///
    /// The strip sits at column 27 of `titlebar.bmp`; its row depends on the
    /// window's state: active, inactive, or one of the two shade-mode rows.
    pub fn title_bar_strip(&self, active: bool, shaded: bool) -> Option<Sprite> {
        let row = match (active, shaded) {
            (true, false) => 0,
            (false, false) => 15,
            (true, true) => 29,
            (false, true) => 42,
        };
        self.cut("titlebar.bmp", 27, row, 275, 14)
    }

    /// The `*.bmpskn` window shape for `window` (e.g. `"main"`), as a
    /// [`Shape::Mask`]. `None` when the skin has no mask for the window.
    pub fn mask(&self, window: &str) -> Option<Shape> {
        let bitmap = self.classic.as_deref()?.mask(window)?;
        Some(Shape::Mask(mask_shape(
            bitmap,
            transparency_key_pixels(bitmap),
        )))
    }

    /// The modern skin's background image scaled (nearest-neighbour) to
    /// `size`, or `None` when there is no modern backdrop.
    pub fn modern_background_sprite(&self, size: (u32, u32)) -> Option<Sprite> {
        let bitmap = self.modern.as_deref()?.background()?;
        if size.0 == 0 || size.1 == 0 || bitmap.width == 0 || bitmap.height == 0 {
            return None;
        }
        let mut pixels = Vec::with_capacity(size.0 as usize * size.1 as usize);
        for y in 0..size.1 {
            let src_y = u32::try_from(u64::from(y) * u64::from(bitmap.height) / u64::from(size.1))
                .unwrap_or(bitmap.height - 1);
            for x in 0..size.0 {
                let src_x =
                    u32::try_from(u64::from(x) * u64::from(bitmap.width) / u64::from(size.0))
                        .unwrap_or(bitmap.width - 1);
                pixels.push(bitmap.pixel(src_x, src_y).unwrap_or_default());
            }
        }
        Some(Sprite {
            width: size.0,
            height: size.1,
            pixels: pixels
                .into_iter()
                .map(|pixel| Color {
                    r: pixel.r,
                    g: pixel.g,
                    b: pixel.b,
                    a: pixel.a,
                })
                .collect(),
        })
    }

    /// Draws a classic sprite (if present) into `rect`; palette rendering is
    /// left to the caller when the sprite is absent.
    pub fn draw_sprite(
        &self,
        canvas: &mut impl crate::canvas::Canvas,
        name: &str,
        rect: crate::canvas::Rect,
    ) {
        if let Some(sprite) = self.sprite(name) {
            canvas.blit(&sprite, rect);
        }
    }
}

/// The classic title bar button art, when the skin has it.
#[derive(Debug, Clone, PartialEq)]
pub struct TitleBarArt {
    /// The app-icon button, drawn as the menu button.
    pub icon: Sprite,
    /// The app-icon button, pressed.
    pub icon_pressed: Sprite,
    /// The minimize button.
    pub minimize: Sprite,
    /// The minimize button, pressed.
    pub minimize_pressed: Sprite,
    /// The shade button.
    pub shade: Sprite,
    /// The shade button, pressed.
    pub shade_pressed: Sprite,
    /// The shade button, in shade mode.
    pub shade_shaded: Sprite,
    /// The shade button, in shade mode, pressed.
    pub shade_shaded_pressed: Sprite,
    /// The close button.
    pub close: Sprite,
    /// The close button, pressed.
    pub close_pressed: Sprite,
}

/// Converts a wa-skin [`Bitmap`] to a wa-ui [`Sprite`].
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

/// Converts a wa-skin [`Pixel`] to a wa-ui [`Color`].
#[must_use]
pub fn color_from_pixel(pixel: Pixel) -> Color {
    Color {
        r: pixel.r,
        g: pixel.g,
        b: pixel.b,
        a: pixel.a,
    }
}
