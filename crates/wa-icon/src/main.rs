//! Generates the rustamp application icon.
//!
//! The mark is drawn by hand into an RGBA buffer — a rounded square in a dark
//! neutral tone with three vertical level bars of different heights in a warm
//! accent — then encoded as PNG. `wa-icon <output-dir>` writes an
//! `icon.iconset` directory for `iconutil` and a `rustamp.ico` (Vista-style
//! PNG-in-ICO) into the given directory. No upstream artwork is used.

#![forbid(unsafe_code)]

use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

/// The iconset entries `iconutil` expects, as (file name, pixel size).
const ICONSET_SIZES: &[(&str, u32)] = &[
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
];

/// The pixel sizes embedded in `rustamp.ico`. The ICO directory encodes a
/// dimension of 256 as a byte of 0, so 256 is the largest representable size.
const ICO_SIZES: &[u32] = &[16, 32, 48, 64, 128, 256];

/// Dark neutral tone of the rounded square background.
const BACKGROUND: [u8; 4] = [38, 40, 44, 255];
/// Warm accent of the three level bars.
const ACCENT: [u8; 4] = [240, 128, 32, 255];

fn main() -> ExitCode {
    let mut args = std::env::args_os();
    let _program = args.next();
    if let Some(output) = args.next()
        && args.next().is_none()
    {
        match generate(Path::new(&output)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("wa-icon: {err}");
                ExitCode::FAILURE
            }
        }
    } else {
        eprintln!("usage: wa-icon <output-dir>");
        ExitCode::from(2)
    }
}

fn generate(output_dir: &Path) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(output_dir)?;
    let iconset = output_dir.join("icon.iconset");
    std::fs::create_dir_all(&iconset)?;
    for (name, size) in ICONSET_SIZES {
        let png = encode_png(*size, &draw(*size))?;
        std::fs::write(iconset.join(name), png)?;
    }
    let entries: Vec<(u32, Vec<u8>)> = ICO_SIZES
        .iter()
        .map(|size| encode_png(*size, &draw(*size)).map(|png| (*size, png)))
        .collect::<Result<Vec<_>, _>>()?;
    std::fs::write(output_dir.join("rustamp.ico"), build_ico(&entries))?;
    Ok(())
}

/// Draws the mark at `size` × `size` into an RGBA buffer.
fn draw(size: u32) -> Vec<u8> {
    let extent = size as f32;
    let margin = extent * 0.125;
    let corner_radius = extent * 0.22;
    // The bars sit in the lower part of the square, bottom-aligned, with
    // heights 45%, 90% and 60% of the bar area.
    let bar_left = extent * 0.28;
    let bar_right = extent * 0.72;
    let bar_bottom = extent * 0.78;
    let bar_top = extent * 0.30;
    let bar_height = bar_bottom - bar_top;
    let gap = (bar_right - bar_left) * 0.12;
    let bar_width = ((bar_right - bar_left) - 2.0 * gap) / 3.0;
    let heights = [0.45_f32, 0.9, 0.6];
    let bars: [(f32, f32, f32); 3] = std::array::from_fn(|index| {
        let left = bar_left + index as f32 * (bar_width + gap);
        (
            left,
            left + bar_width,
            bar_bottom - heights[index] * bar_height,
        )
    });

    let mut pixels = vec![0_u8; usize::try_from(size * size * 4).expect("pixel buffer fits")];
    for y in 0..size {
        for x in 0..size {
            let cx = x as f32 + 0.5;
            let cy = y as f32 + 0.5;
            let color = if bars
                .iter()
                .any(|&(left, right, top)| cx >= left && cx < right && cy >= top && cy < bar_bottom)
            {
                ACCENT
            } else if inside_rounded_rect(cx, cy, margin, extent - margin, corner_radius) {
                BACKGROUND
            } else {
                continue;
            };
            let offset = (usize::try_from(y).expect("row fits in usize")
                * usize::try_from(size).expect("size fits in usize")
                + usize::try_from(x).expect("column fits in usize"))
                * 4;
            pixels[offset..offset + 4].copy_from_slice(&color);
        }
    }
    pixels
}

fn inside_rounded_rect(cx: f32, cy: f32, min: f32, max: f32, radius: f32) -> bool {
    if cx < min || cx >= max || cy < min || cy >= max {
        return false;
    }
    let corner_center = if cx < min + radius && cy < min + radius {
        Some((min + radius, min + radius))
    } else if cx >= max - radius && cy < min + radius {
        Some((max - radius, min + radius))
    } else if cx < min + radius && cy >= max - radius {
        Some((min + radius, max - radius))
    } else if cx >= max - radius && cy >= max - radius {
        Some((max - radius, max - radius))
    } else {
        return true;
    };
    let (ccx, ccy) = corner_center.expect("corner square matched");
    let dx = cx - ccx;
    let dy = cy - ccy;
    dx * dx + dy * dy <= radius * radius
}

fn encode_png(size: u32, pixels: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(pixels)?;
    }
    Ok(bytes)
}

/// Assembles PNG-in-ICO: a six-byte header, one 16-byte directory entry per
/// PNG, then the PNG blobs concatenated in entry order.
fn build_ico(entries: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(
        &u16::try_from(entries.len())
            .expect("ico entry count fits in u16")
            .to_le_bytes(),
    );
    let mut cursor = 6 + 16 * entries.len();
    for (size, png) in entries {
        let dimension = if *size >= 256 {
            0
        } else {
            u8::try_from(*size).expect("ico size fits in a byte")
        };
        out.push(dimension);
        out.push(dimension);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&32_u16.to_le_bytes());
        out.extend_from_slice(
            &u32::try_from(png.len())
                .expect("png payload fits in u32")
                .to_le_bytes(),
        );
        out.extend_from_slice(
            &u32::try_from(cursor)
                .expect("ico offset fits in u32")
                .to_le_bytes(),
        );
        cursor += png.len();
    }
    for (_, png) in entries {
        out.extend_from_slice(png);
    }
    out
}
