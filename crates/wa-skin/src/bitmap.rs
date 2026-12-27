//! Decoded BMP sprites.
//!
//! Skin sprites are uncompressed BMPs: 24-bit or 32-bit `BI_RGB`, stored
//! bottom-up or top-down, with rows padded to 4-byte boundaries. Paletted,
//! RLE and compressed BMPs are rejected.

use crate::SkinError;

/// One RGBA pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pixel {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel.
    pub a: u8,
}

/// A decoded BMP image, rows top-down, pixels in row-major order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major pixels, length `width * height`.
    pub pixels: Vec<Pixel>,
}

/// The largest width or height a bitmap may have.
pub(crate) const MAX_DIMENSION: u32 = 4096;

/// The largest number of pixels the images of one skin may decode to.
///
/// The archive caps the *compressed* content of a skin at 64 MiB, but the
/// images of a skin are kept in memory as decoded pixels for as long as the
/// skin is loaded, so they need a budget of their own: a handful of large
/// images decode into far more than the archive ever held. The budget is
/// 48 MiB of pixels (four bytes each), which is enough for a 4K background
/// and a handful of images.
pub const MAX_SKIN_PIXELS: u64 = 12 * 1024 * 1024;

/// The budget for the decoded pixels of one skin.
///
/// An image is measured against the budget before its pixels are allocated
/// and charged against it once it has been decoded, so a skin that asks for
/// more than the budget allows is refused instead of filling the memory of
/// the machine.
#[derive(Debug, Clone)]
pub(crate) struct PixelBudget {
    remaining: u64,
    limit: u64,
}

impl PixelBudget {
    /// A budget of `limit` pixels.
    pub(crate) fn new(limit: u64) -> Self {
        Self {
            remaining: limit,
            limit,
        }
    }

    /// Whether `pixels` more pixels fit in the budget.
    pub(crate) fn allows(&self, pixels: u64) -> bool {
        pixels <= self.remaining
    }

    /// Charges `pixels` against the budget.
    ///
    /// The budget was checked with [`PixelBudget::allows`] before the pixels
    /// were allocated, so the charge always fits.
    pub(crate) fn charge(&mut self, pixels: u64) {
        self.remaining = self.remaining.saturating_sub(pixels);
    }

    /// The error for an image that does not fit into the budget.
    pub(crate) fn too_many(&self, pixels: u64) -> SkinError {
        SkinError::TooManyPixels {
            pixels,
            limit: self.limit,
        }
    }
}

impl Bitmap {
    /// Build a bitmap from raw pixels; the length must be `width * height`
    /// and dimensions must not exceed 4096.
    pub fn new(width: u32, height: u32, pixels: Vec<Pixel>) -> Result<Self, SkinError> {
        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(SkinError::Bmp(format!(
                "dimension {width}x{height} exceeds {MAX_DIMENSION}x{MAX_DIMENSION}"
            )));
        }
        let expected = usize::try_from(width)
            .ok()
            .and_then(|w| w.checked_mul(usize::try_from(height).ok()?))
            .ok_or_else(|| SkinError::Bmp("dimension overflow".to_string()))?;
        if pixels.len() != expected {
            return Err(SkinError::Bmp(format!(
                "pixel count {} does not match {width}x{height} ({expected})",
                pixels.len()
            )));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Pixel at `(x, y)`, or `None` when out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Pixel> {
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

    /// Cut a sub-rectangle, or `None` when the rectangle is empty or extends
    /// past the bitmap.
    pub fn cut(&self, x: u32, y: u32, width: u32, height: u32) -> Option<Bitmap> {
        if width == 0 || height == 0 || x >= self.width || y >= self.height {
            return None;
        }
        if x.checked_add(width)? > self.width || y.checked_add(height)? > self.height {
            return None;
        }
        let mut pixels = Vec::with_capacity(
            usize::try_from(width)
                .ok()?
                .checked_mul(usize::try_from(height).ok()?)?,
        );
        for row in 0..height {
            for col in 0..width {
                pixels.push(self.pixel(x + col, y + row)?);
            }
        }
        Some(Bitmap {
            width,
            height,
            pixels,
        })
    }

    /// The number of pixels a BMP in `bytes` decodes to.
    ///
    /// The header is parsed, so the answer is known before the pixels are
    /// allocated.
    pub(crate) fn bmp_pixel_count(bytes: &[u8]) -> Result<u64, SkinError> {
        let header = parse_header(bytes)?;
        Ok(u64::from(header.width) * u64::from(header.height))
    }

    /// Decode an uncompressed BMP.
    pub fn decode_bmp(bytes: &[u8]) -> Result<Self, SkinError> {
        let header = parse_header(bytes)?;
        let width = header.width;
        let height = header.height;
        let bytes_per_pixel = usize::from(header.bit_count / 8);
        let stride = (width as usize)
            .checked_mul(bytes_per_pixel)
            .and_then(|row| row.checked_add(3).map(|v| v / 4 * 4))
            .ok_or_else(|| SkinError::Bmp("stride overflow".to_string()))?;
        let total = stride
            .checked_mul(height as usize)
            .ok_or_else(|| SkinError::Bmp("image size overflow".to_string()))?;
        let data = bytes
            .get(
                header.data_offset
                    ..header
                        .data_offset
                        .checked_add(total)
                        .ok_or_else(|| SkinError::Bmp("pixel data offset overflow".to_string()))?,
            )
            .ok_or_else(|| SkinError::Bmp("truncated pixel data".to_string()))?;

        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        let stored_rows = if header.top_down {
            (0..height).collect::<Vec<_>>()
        } else {
            (0..height).rev().collect::<Vec<_>>()
        };
        for stored_row in stored_rows {
            let row_start = stored_row as usize * stride;
            for x in 0..width {
                let offset = row_start + x as usize * bytes_per_pixel;
                let (blue, green, red, alpha) = match bytes_per_pixel {
                    3 => (data[offset], data[offset + 1], data[offset + 2], 255),
                    _ => (
                        data[offset],
                        data[offset + 1],
                        data[offset + 2],
                        data[offset + 3],
                    ),
                };
                pixels.push(Pixel {
                    r: red,
                    g: green,
                    b: blue,
                    a: alpha,
                });
            }
        }
        Self::new(width, height, pixels)
    }
}

/// Validated BMP header fields.
struct BmpHeader {
    width: u32,
    height: u32,
    top_down: bool,
    bit_count: u16,
    data_offset: usize,
}

fn parse_header(bytes: &[u8]) -> Result<BmpHeader, SkinError> {
    let get_u16 = |offset: usize| -> Result<u16, SkinError> {
        let slice = bytes
            .get(offset..offset + 2)
            .ok_or_else(|| SkinError::Bmp("truncated header".to_string()))?;
        Ok(u16::from_le_bytes([slice[0], slice[1]]))
    };
    let get_u32 = |offset: usize| -> Result<u32, SkinError> {
        let slice = bytes
            .get(offset..offset + 4)
            .ok_or_else(|| SkinError::Bmp("truncated header".to_string()))?;
        Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };
    let get_i32 = |offset: usize| -> Result<i32, SkinError> {
        Ok(i32::from_le_bytes(get_u32(offset)?.to_le_bytes()))
    };

    if bytes.len() < 54 {
        return Err(SkinError::Bmp("truncated header".to_string()));
    }
    if &bytes[0..2] != b"BM" {
        return Err(SkinError::Bmp("missing BM magic".to_string()));
    }
    let data_offset = usize::try_from(get_u32(10)?)
        .map_err(|_| SkinError::Bmp("invalid data offset".to_string()))?;
    let header_size = get_u32(14)?;
    if header_size != 40 {
        return Err(SkinError::Bmp(format!(
            "unsupported BITMAPINFOHEADER size {header_size}"
        )));
    }
    let raw_width = get_i32(18)?;
    let raw_height = get_i32(22)?;
    let planes = get_u16(26)?;
    let bit_count = get_u16(28)?;
    let compression = get_u32(30)?;
    if planes != 1 {
        return Err(SkinError::Bmp(format!("unsupported plane count {planes}")));
    }
    if bit_count != 24 && bit_count != 32 {
        return Err(SkinError::Bmp(format!(
            "unsupported bit depth {bit_count} (want 24 or 32)"
        )));
    }
    if compression != 0 {
        return Err(SkinError::Bmp(format!(
            "compressed BMP (compression {compression})"
        )));
    }
    if raw_width <= 0 || raw_height == 0 {
        return Err(SkinError::Bmp(format!(
            "invalid dimensions {raw_width}x{raw_height}"
        )));
    }
    let width =
        u32::try_from(raw_width).map_err(|_| SkinError::Bmp("invalid width".to_string()))?;
    let top_down = raw_height < 0;
    let height = raw_height.unsigned_abs();
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(SkinError::Bmp(format!(
            "dimension {width}x{height} exceeds {MAX_DIMENSION}x{MAX_DIMENSION}"
        )));
    }
    Ok(BmpHeader {
        width,
        height,
        top_down,
        bit_count,
        data_offset,
    })
}
