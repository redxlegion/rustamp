//! Classic window geometry and `*.bmpskn` window-shape masks.
//!
//! `*.bmpskn` files carry a window shape: pixels equal to the magenta
//! transparency key mark transparent shape pixels. The key is found by
//! frequency, so a mask without any magenta pixel is treated as fully opaque
//! (the 24-bit case: every pixel is opaque by construction).

use std::collections::BTreeMap;

use crate::{Bitmap, Pixel};

/// Main window size in logical pixels.
pub const MAIN_WINDOW_SIZE: (u32, u32) = (275, 116);
/// Main window width in logical pixels.
pub const MAIN_WINDOW_WIDTH: u32 = 275;
/// Main window height in logical pixels.
pub const MAIN_WINDOW_HEIGHT: u32 = 116;
/// Title bar height in logical pixels.
pub const TITLEBAR_HEIGHT: u32 = 14;

fn pack(pixel: Pixel) -> u32 {
    (u32::from(pixel.r) << 24)
        | (u32::from(pixel.g) << 16)
        | (u32::from(pixel.b) << 8)
        | u32::from(pixel.a)
}

/// The transparency key of a `*.bmpskn` mask: the most frequent pixel colour
/// matching the magenta convention (`r >= 0xF0 && b >= 0xF0 && g <= 0x10`),
/// packed as `(r << 24) | (g << 16) | (b << 8) | a`. Returns `0` when no
/// magenta pixel is present, meaning the mask has no transparent pixels.
#[must_use]
pub fn transparency_key_pixels(mask: &Bitmap) -> u32 {
    let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
    for pixel in &mask.pixels {
        if pixel.r >= 0xF0 && pixel.b >= 0xF0 && pixel.g <= 0x10 {
            *counts.entry(pack(*pixel)).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map_or(0, |(key, _)| key)
}

/// Row-major opaque/transparent shape for a `*.bmpskn` mask: `true` where the
/// pixel is opaque. Pixels equal to `key` are transparent; when `key` is `0`
/// (no magenta found) every pixel is opaque. Alpha is ignored.
#[must_use]
pub fn mask_shape(mask: &Bitmap, key: u32) -> Vec<bool> {
    if key == 0 {
        return vec![true; mask.pixels.len()];
    }
    mask.pixels
        .iter()
        .map(|pixel| pack(*pixel) != key)
        .collect()
}
