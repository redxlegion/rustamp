#![allow(missing_docs)]

use std::io::Cursor;
use std::io::Write;

use wa_skin::{
    Archive, Bitmap, ClassicSkin, FontKind, Pixel, assemble_classic, glyph_grid, mask_shape,
    transparency_key_pixels,
};

fn make_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
    buffer.into_inner()
}

fn named(entries: Vec<(&str, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    entries
        .into_iter()
        .map(|(name, data)| (name.to_string(), data))
        .collect()
}

/// Build a 24-bit bottom-up BMP of the given size; `pixel` maps (x, y) to
/// (r, g, b) in top-down coordinates.
fn bmp24(width: u32, height: u32, pixel: impl Fn(u32, u32) -> (u8, u8, u8)) -> Vec<u8> {
    let bytes_per_pixel = 3;
    let stride = (width as usize * bytes_per_pixel).div_ceil(4) * 4;
    let mut data = Vec::new();
    for y in (0..height).rev() {
        for x in 0..width {
            let (r, g, b) = pixel(x, y);
            data.extend_from_slice(&[b, g, r]);
        }
        data.resize(data.len() + (stride - width as usize * bytes_per_pixel), 0);
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&u32::try_from(54 + data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&i32::try_from(width).unwrap().to_le_bytes());
    out.extend_from_slice(&i32::try_from(height).unwrap().to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&data);
    out
}

fn classic_with(entries: Vec<(&str, Vec<u8>)>) -> ClassicSkin {
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();
    assemble_classic(&archive).unwrap()
}

fn packed(pixel: Pixel) -> u32 {
    (u32::from(pixel.r) << 24)
        | (u32::from(pixel.g) << 16)
        | (u32::from(pixel.b) << 8)
        | u32::from(pixel.a)
}

#[test]
fn glyph_grid_reports_upstream_cell_geometry() {
    assert_eq!(glyph_grid(FontKind::Text), (5, 6, 31, 65));
    assert_eq!(glyph_grid(FontKind::Numbers), (9, 13, 12, 48));
    assert_eq!(glyph_grid(FontKind::NumbersEx), (9, 13, 12, 48));
}

#[test]
fn text_font_extracts_5x6_cells_with_category_mapping() {
    // 31 cells per row, 3 rows: cell (cx, cy) is solid colour r = cy*31+cx.
    let bytes = bmp24(155, 18, |x, y| {
        let index = (y / 6) * 31 + (x / 5);
        (u8::try_from(index).unwrap(), 0, 0)
    });
    let classic = classic_with(vec![("text.bmp", bytes)]);
    let font = classic.font(FontKind::Text).expect("text font");
    // 'A' is cell (0, 0), 'B' is cell (1, 0), '0' is cell (0, 1).
    assert_eq!(font.glyph('A').unwrap().pixels[0].r, 0);
    assert_eq!(font.glyph('B').unwrap().pixels[0].r, 1);
    assert_eq!(font.glyph('0').unwrap().pixels[0].r, 31);
    // ' ' maps to cell (30, 0); '~' maps to cell (24, 1).
    assert_eq!(font.glyph(' ').unwrap().pixels[0].r, 30);
    assert_eq!(font.glyph('~').unwrap().pixels[0].r, 31 + 24);
    assert_eq!(font.glyph('A').unwrap().width, 5);
    assert_eq!(font.glyph('A').unwrap().height, 6);
}

#[test]
fn the_font_background_is_transparent() {
    // The sheet's top-left pixel is the background the glyphs are drawn
    // over, so it is left transparent in the glyphs.
    let bytes = bmp24(155, 18, |x, y| {
        let index = (y / 6) * 31 + (x / 5);
        if index == 0 { (0, 0, 0) } else { (0, 255, 0) }
    });
    let classic = classic_with(vec![("text.bmp", bytes)]);
    let font = classic.font(FontKind::Text).expect("text font");
    // The 'A' cell is the one the background was taken from.
    assert_eq!(font.glyph('A').unwrap().pixels[0].a, 0, "the background");
    assert_eq!(font.glyph('B').unwrap().pixels[0].a, 255, "the ink");
}

#[test]
fn numbers_font_extracts_9x13_cells() {
    // 12 cells per row, one row: cell d is solid colour r = d.
    let bytes = bmp24(108, 13, |x, _y| (u8::try_from(x / 9).unwrap(), 0, 0));
    let classic = classic_with(vec![("numbers.bmp", bytes)]);
    let font = classic.font(FontKind::Numbers).expect("numbers font");
    assert_eq!(font.glyph('3').unwrap().pixels[0].r, 3);
    assert_eq!(font.glyph('9').unwrap().pixels[0].r, 9);
    assert_eq!(font.glyph('-').unwrap().pixels[0].r, 10);
    assert_eq!(font.glyph('3').unwrap().width, 9);
    assert_eq!(font.glyph('3').unwrap().height, 13);
    assert!(font.glyph('x').is_none());
    assert!(font.glyph('A').is_none());
}

#[test]
fn glyph_out_of_range_returns_none() {
    let bytes = bmp24(155, 18, |_x, _y| (0, 0, 0));
    let classic = classic_with(vec![("text.bmp", bytes)]);
    let font = classic.font(FontKind::Text).expect("text font");
    assert!(font.glyph('\u{20AC}').is_none());
}

#[test]
fn font_returns_none_when_sprite_missing_or_too_small() {
    // A skin with a sprite, but no text.bmp.
    let empty = classic_with(vec![("main.bmp", bmp24(1, 1, |_, _| (0, 0, 0)))]);
    assert!(empty.font(FontKind::Text).is_none());
    // Two rows only: the third row (y = 12) cannot be cut.
    let short = bmp24(155, 12, |_x, _y| (0, 0, 0));
    let classic = classic_with(vec![("text.bmp", short)]);
    assert!(classic.font(FontKind::Text).is_none());
}

#[test]
fn gen_font_is_not_fixed_grid() {
    let bytes = bmp24(100, 100, |_x, _y| (0, 0, 0));
    let classic = classic_with(vec![("gen.bmp", bytes)]);
    assert!(classic.font(FontKind::Gen).is_none());
    assert!(classic.font(FontKind::GenEx).is_none());
}

#[test]
fn transparency_key_finds_magenta() {
    let magenta = Pixel {
        r: 255,
        g: 0,
        b: 255,
        a: 255,
    };
    let red = Pixel {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    let mask = Bitmap::new(4, 1, vec![magenta, red, magenta, red]).unwrap();
    assert_eq!(transparency_key_pixels(&mask), packed(magenta));
}

#[test]
fn transparency_key_rejects_colourful_mask() {
    let pink = Pixel {
        r: 255,
        g: 100,
        b: 255,
        a: 255,
    };
    let green = Pixel {
        r: 0,
        g: 200,
        b: 0,
        a: 255,
    };
    let mask = Bitmap::new(2, 1, vec![pink, green]).unwrap();
    assert_eq!(transparency_key_pixels(&mask), 0);
}

#[test]
fn mask_shape_inverts_key_pixels() {
    let magenta = Pixel {
        r: 255,
        g: 0,
        b: 255,
        a: 255,
    };
    let red = Pixel {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    let mask = Bitmap::new(3, 1, vec![magenta, red, magenta]).unwrap();
    let key = transparency_key_pixels(&mask);
    assert_eq!(mask_shape(&mask, key), vec![false, true, false]);
    // No key found: every pixel is opaque.
    assert_eq!(mask_shape(&mask, 0), vec![true, true, true]);
}

#[test]
fn mask_without_magenta_is_all_opaque() {
    let red = Pixel {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    let mask = Bitmap::new(2, 2, vec![red; 4]).unwrap();
    assert_eq!(transparency_key_pixels(&mask), 0);
    assert_eq!(mask_shape(&mask, 0), vec![true; 4]);
}
