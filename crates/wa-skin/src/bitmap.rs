//! Decoded BMP sprites.
//!
//! Skin sprites are uncompressed BMPs: 8-bit paletted, 24-bit or 32-bit
//! `BI_RGB`, stored bottom-up or top-down, with rows padded to 4-byte
//! boundaries. RLE and compressed BMPs are rejected.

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

    /// Decode a BMP.
    ///
    /// Uncompressed images (`BI_RGB`) of 1, 4, 8, 24 or 32 bits and the
    /// run-length encoded paletted forms (`BI_RLE8` and `BI_RLE4`) are
    /// decoded; the classic's sprites use all of them.
    pub fn decode_bmp(bytes: &[u8]) -> Result<Self, SkinError> {
        let header = parse_header(bytes)?;
        match header.compression {
            0 => Self::decode_uncompressed(bytes, &header),
            1 => Self::decode_rle(bytes, &header, RleDepth::Eight),
            2 => Self::decode_rle(bytes, &header, RleDepth::Four),
            compression => Err(SkinError::Bmp(format!(
                "unsupported BMP compression {compression}"
            ))),
        }
    }

    /// Decodes an uncompressed image, with rows padded to 4-byte boundaries.
    fn decode_uncompressed(bytes: &[u8], header: &BmpHeader) -> Result<Self, SkinError> {
        let width = header.width as usize;
        let height = header.height as usize;
        let palette = read_palette(bytes, header)?;
        // The row holds whole bytes: a 1-bit image packs 8 pixels to a byte,
        // a 4-bit image 2 pixels to a byte.
        let bits_per_row = width
            .checked_mul(usize::from(header.bit_count))
            .ok_or_else(|| SkinError::Bmp("row overflow".to_string()))?;
        let row_bytes = bits_per_row.div_ceil(8);
        let stride = row_bytes
            .checked_add(3)
            .map(|value| value / 4 * 4)
            .ok_or_else(|| SkinError::Bmp("stride overflow".to_string()))?;
        let total = stride
            .checked_mul(height)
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

        let mut pixels = Vec::with_capacity(width * height);
        for stored_row in 0..height {
            let row_start = stored_row * stride;
            for x in 0..width {
                let index = match header.bit_count {
                    1 => {
                        let byte = data[row_start + x / 8];
                        usize::from((byte >> (7 - (x % 8))) & 1)
                    }
                    4 => {
                        let byte = data[row_start + x / 2];
                        if x % 2 == 0 {
                            usize::from(byte >> 4)
                        } else {
                            usize::from(byte & 0x0f)
                        }
                    }
                    8 => usize::from(data[row_start + x]),
                    24 => {
                        let offset = row_start + x * 3;
                        pixels.push(Pixel {
                            r: data[offset + 2],
                            g: data[offset + 1],
                            b: data[offset],
                            a: 255,
                        });
                        continue;
                    }
                    _ => {
                        let offset = row_start + x * 4;
                        pixels.push(Pixel {
                            r: data[offset + 2],
                            g: data[offset + 1],
                            b: data[offset],
                            a: data[offset + 3],
                        });
                        continue;
                    }
                };
                let entry = palette.get(index).copied().unwrap_or((0, 0, 0, 255));
                pixels.push(Pixel {
                    r: entry.0,
                    g: entry.1,
                    b: entry.2,
                    a: entry.3,
                });
            }
        }
        // The rows of a bottom-up image are stored from the last row up.
        if !header.top_down {
            pixels = flip_rows(pixels, width, height);
        }
        Self::new(header.width, header.height, pixels)
    }

    /// Decodes a run-length encoded paletted image.
    ///
    /// The runs fill the image from the bottom row up, the way the rows are
    /// stored, so the result is flipped at the end like an uncompressed
    /// image.
    fn decode_rle(bytes: &[u8], header: &BmpHeader, depth: RleDepth) -> Result<Self, SkinError> {
        let width = header.width as usize;
        let height = header.height as usize;
        let palette = read_palette(bytes, header)?;
        let data = bytes
            .get(header.data_offset..)
            .ok_or_else(|| SkinError::Bmp("truncated pixel data".to_string()))?;

        let mut pixels = vec![Pixel::default(); width * height];
        let mut row = 0_usize;
        let mut column = 0_usize;
        let mut index = 0_usize;
        while index + 1 < data.len() {
            let count = usize::from(data[index]);
            let value = data[index + 1];
            index += 2;
            if count != 0 {
                // An encoded run: `count` pixels of the colour `value`.
                let colour = palette
                    .get(usize::from(value))
                    .copied()
                    .unwrap_or((0, 0, 0, 255));
                for _ in 0..count {
                    place(&mut pixels, width, height, row, column, colour);
                    column += 1;
                }
                continue;
            }
            match value {
                0 => {
                    // The end of a row.
                    row += 1;
                    column = 0;
                }
                1 => break,
                2 => {
                    // A delta: skip `dx` columns and `dy` rows.
                    let Some(delta) = data.get(index..index + 2) else {
                        break;
                    };
                    column += usize::from(delta[0]);
                    row += usize::from(delta[1]);
                    index += 2;
                }
                _ => {
                    // An absolute run: `value` pixels follow, padded to an
                    // even number of bytes.
                    let count = usize::from(value);
                    let packed = match depth {
                        RleDepth::Eight => count,
                        RleDepth::Four => count.div_ceil(2),
                    };
                    let Some(run) = data.get(index..index + packed) else {
                        break;
                    };
                    for pixel in 0..count {
                        let colour_index = match depth {
                            RleDepth::Eight => usize::from(run[pixel]),
                            RleDepth::Four => {
                                let byte = run[pixel / 2];
                                if pixel % 2 == 0 {
                                    usize::from(byte >> 4)
                                } else {
                                    usize::from(byte & 0x0f)
                                }
                            }
                        };
                        let colour = palette.get(colour_index).copied().unwrap_or((0, 0, 0, 255));
                        place(&mut pixels, width, height, row, column, colour);
                        column += 1;
                    }
                    index += packed + (packed & 1);
                }
            }
            if row >= height {
                break;
            }
        }
        let pixels = if header.top_down {
            pixels
        } else {
            flip_rows(pixels, width, height)
        };
        Self::new(header.width, header.height, pixels)
    }
}

/// The pixel depth of a run-length encoded image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RleDepth {
    /// One index per byte.
    Eight,
    /// Two indices per byte.
    Four,
}

/// Writes one pixel of a run-length encoded image, ignoring the pixels that
/// fall outside the image.
fn place(
    pixels: &mut [Pixel],
    width: usize,
    height: usize,
    row: usize,
    column: usize,
    colour: (u8, u8, u8, u8),
) {
    if row >= height || column >= width {
        return;
    }
    let index = row * width + column;
    pixels[index] = Pixel {
        r: colour.0,
        g: colour.1,
        b: colour.2,
        a: colour.3,
    };
}

/// Turns the rows of a bottom-up image the right way up.
fn flip_rows(pixels: Vec<Pixel>, width: usize, height: usize) -> Vec<Pixel> {
    let mut flipped = pixels;
    let mut top = 0;
    let mut bottom = height.saturating_sub(1) * width;
    while top < bottom {
        let (head, tail) = flipped.split_at_mut(bottom);
        head[top..top + width].swap_with_slice(&mut tail[..width]);
        top += width;
        bottom -= width;
    }
    flipped
}

/// Reads the colour palette of a paletted image.
///
/// The palette follows the header: one 4-byte BGRA entry per colour, with
/// the entries the header does not account for left black. The colours are
/// returned as `(r, g, b, a)`.
fn read_palette(bytes: &[u8], header: &BmpHeader) -> Result<Vec<(u8, u8, u8, u8)>, SkinError> {
    let mut palette = vec![(0u8, 0u8, 0u8, 255u8); 256];
    for (index, entry) in palette.iter_mut().enumerate().take(header.palette_entries) {
        let offset = header.palette_offset + index * 4;
        let slice = bytes
            .get(offset..offset + 4)
            .ok_or_else(|| SkinError::Bmp("truncated palette".to_string()))?;
        *entry = (slice[2], slice[1], slice[0], 255);
    }
    Ok(palette)
}

/// Validated BMP header fields.
struct BmpHeader {
    width: u32,
    height: u32,
    top_down: bool,
    bit_count: u16,
    data_offset: usize,
    /// The compression method: `BI_RGB`, `BI_RLE8` or `BI_RLE4`.
    compression: u32,
    /// Where the colour palette starts, for a paletted image.
    palette_offset: usize,
    /// How many palette entries the image has.
    palette_entries: usize,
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
    if !matches!(bit_count, 1 | 4 | 8 | 24 | 32) {
        return Err(SkinError::Bmp(format!(
            "unsupported bit depth {bit_count} (want 1, 4, 8, 24 or 32)"
        )));
    }
    if !matches!(compression, 0..=2) {
        return Err(SkinError::Bmp(format!(
            "unsupported BMP compression {compression}"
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
    // A paletted image's palette follows the header; `biClrUsed` gives how
    // many entries it holds, and the rest are black.
    let palette_offset = 14 + usize::try_from(header_size).unwrap_or(usize::MAX);
    let palette_entries = if matches!(bit_count, 1 | 4 | 8) {
        let used = get_u32(46)?;
        let used = if used == 0 { 1u32 << bit_count } else { used };
        usize::try_from(used).unwrap_or(0).min(256)
    } else {
        0
    };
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
        compression,
        palette_offset,
        palette_entries,
    })
}
