#![allow(missing_docs)]

use wa_skin::{Bitmap, Pixel, SkinError};

/// Build a BMP: `pixel(x, y)` is the top-down image pixel, returned as
/// `(r, g, b, a)`. Rows are padded to 4-byte boundaries.
fn make_bmp(
    width: u32,
    height: u32,
    top_down: bool,
    bit_count: u16,
    pixel: impl Fn(u32, u32) -> (u8, u8, u8, u8),
) -> Vec<u8> {
    let bytes_per_pixel = usize::from(bit_count / 8);
    let stride = (width as usize * bytes_per_pixel).div_ceil(4) * 4;
    let mut data = Vec::with_capacity(stride * height as usize);
    let stored_rows: Vec<u32> = if top_down {
        (0..height).collect()
    } else {
        (0..height).rev().collect()
    };
    for y in stored_rows {
        for x in 0..width {
            let (r, g, b, a) = pixel(x, y);
            data.push(b);
            data.push(g);
            data.push(r);
            if bit_count == 32 {
                data.push(a);
            }
        }
        data.resize(data.len() + (stride - width as usize * bytes_per_pixel), 0);
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    let file_size = u32::try_from(54 + data.len()).unwrap();
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved
    out.extend_from_slice(&54u32.to_le_bytes()); // data offset
    out.extend_from_slice(&40u32.to_le_bytes()); // header size
    out.extend_from_slice(&i32::try_from(width).unwrap().to_le_bytes());
    let signed_height: i32 = if top_down {
        -i32::try_from(height).unwrap()
    } else {
        i32::try_from(height).unwrap()
    };
    out.extend_from_slice(&signed_height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&bit_count.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // compression: BI_RGB
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes()); // image size
    out.extend_from_slice(&2835u32.to_le_bytes()); // x ppm
    out.extend_from_slice(&2835u32.to_le_bytes()); // y ppm
    out.extend_from_slice(&0u32.to_le_bytes()); // palette colors
    out.extend_from_slice(&0u32.to_le_bytes()); // important colors
    out.extend_from_slice(&data);
    out
}

fn two_by_two(x: u32, y: u32) -> (u8, u8, u8, u8) {
    match (x, y) {
        (0, 0) => (255, 0, 0, 255),
        (1, 0) => (0, 255, 0, 255),
        (0, 1) => (0, 0, 255, 255),
        _ => (255, 255, 255, 255),
    }
}

#[test]
fn decodes_24_bit_bottom_up() {
    let bmp = Bitmap::decode_bmp(&make_bmp(2, 2, false, 24, two_by_two)).unwrap();
    assert_eq!(bmp.width, 2);
    assert_eq!(bmp.height, 2);
    assert_eq!(
        bmp.pixel(0, 0),
        Some(Pixel {
            r: 255,
            g: 0,
            b: 0,
            a: 255
        })
    );
    assert_eq!(
        bmp.pixel(1, 0),
        Some(Pixel {
            r: 0,
            g: 255,
            b: 0,
            a: 255
        })
    );
    assert_eq!(
        bmp.pixel(0, 1),
        Some(Pixel {
            r: 0,
            g: 0,
            b: 255,
            a: 255
        })
    );
    assert_eq!(
        bmp.pixel(1, 1),
        Some(Pixel {
            r: 255,
            g: 255,
            b: 255,
            a: 255
        })
    );
    assert_eq!(bmp.pixel(2, 0), None);
}

#[test]
fn decodes_24_bit_top_down() {
    let bmp = Bitmap::decode_bmp(&make_bmp(2, 2, true, 24, two_by_two)).unwrap();
    assert_eq!(
        bmp.pixel(0, 0),
        Some(Pixel {
            r: 255,
            g: 0,
            b: 0,
            a: 255
        })
    );
    assert_eq!(
        bmp.pixel(0, 1),
        Some(Pixel {
            r: 0,
            g: 0,
            b: 255,
            a: 255
        })
    );
}

#[test]
fn decodes_32_bit_with_alpha() {
    let bmp = Bitmap::decode_bmp(&make_bmp(1, 1, false, 32, |_, _| (10, 20, 30, 128))).unwrap();
    assert_eq!(
        bmp.pixel(0, 0),
        Some(Pixel {
            r: 10,
            g: 20,
            b: 30,
            a: 128
        })
    );
}

#[test]
fn row_padding_is_skipped() {
    // Width 1, 24-bit: stride is 4, one pad byte per row.
    let bmp = Bitmap::decode_bmp(&make_bmp(1, 3, false, 24, |_, y| {
        (u8::try_from(y * 50).unwrap(), 0, 0, 255)
    }))
    .unwrap();
    assert_eq!(bmp.pixel(0, 0).map(|p| p.r), Some(0));
    assert_eq!(bmp.pixel(0, 1).map(|p| p.r), Some(50));
    assert_eq!(bmp.pixel(0, 2).map(|p| p.r), Some(100));
}

#[test]
fn rejects_bad_magic_and_truncated_headers() {
    let mut bad = make_bmp(1, 1, false, 24, |_, _| (0, 0, 0, 255));
    bad[0] = b'X';
    assert!(matches!(Bitmap::decode_bmp(&bad), Err(SkinError::Bmp(_))));
    assert!(matches!(
        Bitmap::decode_bmp(&bad[..10]),
        Err(SkinError::Bmp(_))
    ));
    assert!(matches!(Bitmap::decode_bmp(&[]), Err(SkinError::Bmp(_))));
}

/// Builds an 8-bit paletted BMP: `index(x, y)` gives the palette index of
/// the top-down pixel, and `palette` the colours of the indices.
fn make_paletted_bmp(
    width: u32,
    height: u32,
    palette: &[(u8, u8, u8)],
    index: impl Fn(u32, u32) -> u8,
) -> Vec<u8> {
    let stride = (width as usize).div_ceil(4) * 4;
    let mut data = Vec::with_capacity(stride * height as usize);
    for y in (0..height).rev() {
        for x in 0..width {
            data.push(index(x, y));
        }
        data.resize(data.len() + (stride - width as usize), 0);
    }
    let palette_bytes = palette.len() * 4;
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(
        &u32::try_from(54 + palette_bytes + data.len())
            .unwrap()
            .to_le_bytes(),
    );
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved
    out.extend_from_slice(&u32::try_from(54 + palette_bytes).unwrap().to_le_bytes()); // data offset
    out.extend_from_slice(&40u32.to_le_bytes()); // header size
    out.extend_from_slice(&i32::try_from(width).unwrap().to_le_bytes());
    out.extend_from_slice(&i32::try_from(height).unwrap().to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&8u16.to_le_bytes()); // bit count
    out.extend_from_slice(&0u32.to_le_bytes()); // compression: BI_RGB
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(palette.len()).unwrap().to_le_bytes()); // palette colours
    out.extend_from_slice(&0u32.to_le_bytes()); // important colours
    for (r, g, b) in palette {
        out.extend_from_slice(&[*b, *g, *r, 0]);
    }
    out.extend_from_slice(&data);
    out
}

#[test]
fn decodes_8_bit_paletted() {
    let palette = [(0, 0, 0), (255, 0, 0), (0, 255, 0)];
    let bmp = Bitmap::decode_bmp(&make_paletted_bmp(2, 2, &palette, |x, y| {
        u8::try_from(x + y).unwrap()
    }))
    .unwrap();
    assert_eq!(bmp.width, 2);
    assert_eq!(bmp.height, 2);
    assert_eq!(bmp.pixel(0, 0).map(|p| p.r), Some(0));
    assert_eq!(bmp.pixel(1, 0).map(|p| p.r), Some(255));
    assert_eq!(bmp.pixel(0, 1).map(|p| p.r), Some(255));
}

#[test]
fn decodes_run_length_encoded_images() {
    // A two by two image, stored bottom up: the runs fill the bottom row
    // first, so the red run of two pixels is the lower one.
    let palette = [(0, 0, 0), (255, 0, 0), (0, 255, 0)];
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"BM");
    bytes.extend_from_slice(&0u32.to_le_bytes()); // file size, patched below
    bytes.extend_from_slice(&0u32.to_le_bytes()); // reserved
    bytes.extend_from_slice(&0u32.to_le_bytes()); // data offset, patched below
    bytes.extend_from_slice(&40u32.to_le_bytes());
    bytes.extend_from_slice(&2i32.to_le_bytes());
    bytes.extend_from_slice(&2i32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&8u16.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes()); // compression: BI_RLE8
    bytes.extend_from_slice(&0u32.to_le_bytes()); // image size
    bytes.extend_from_slice(&2835u32.to_le_bytes());
    bytes.extend_from_slice(&2835u32.to_le_bytes());
    bytes.extend_from_slice(&3u32.to_le_bytes()); // palette colours
    bytes.extend_from_slice(&0u32.to_le_bytes());
    for (r, g, b) in palette {
        bytes.extend_from_slice(&[b, g, r, 0]);
    }
    // The bottom row: two green pixels, then the end of the row.
    bytes.extend_from_slice(&[2, 2, 0, 0]);
    // The top row: one red pixel, one black pixel, then the end of the bitmap.
    bytes.extend_from_slice(&[1, 1, 1, 0, 0, 1]);
    let data_offset = u32::try_from(bytes.len() - 10).unwrap();
    let file_size = u32::try_from(bytes.len()).unwrap();
    bytes[10..14].copy_from_slice(&data_offset.to_le_bytes());
    bytes[2..6].copy_from_slice(&file_size.to_le_bytes());

    let bmp = Bitmap::decode_bmp(&bytes).unwrap();
    assert_eq!(bmp.width, 2);
    assert_eq!(bmp.height, 2);
    assert_eq!(bmp.pixel(0, 0).map(|p| p.r), Some(255), "the top row");
    assert_eq!(bmp.pixel(1, 1).map(|p| p.g), Some(255), "the bottom row");
}

#[test]
fn rejects_unsupported_compression() {
    let mut rle = make_bmp(1, 1, false, 24, |_, _| (0, 0, 0, 255));
    rle[30..34].copy_from_slice(&3u32.to_le_bytes()); // compression = BI_BITFIELDS
    assert!(matches!(Bitmap::decode_bmp(&rle), Err(SkinError::Bmp(_))));
}

#[test]
fn rejects_oversized_dimensions() {
    // Header claims 4097 wide; no pixel data needed — the dimension check fires first.
    let mut bytes = make_bmp(1, 1, false, 24, |_, _| (0, 0, 0, 255));
    bytes[18..22].copy_from_slice(&4097i32.to_le_bytes());
    assert!(matches!(Bitmap::decode_bmp(&bytes), Err(SkinError::Bmp(_))));
}

#[test]
fn cut_returns_sub_rectangle_and_rejects_out_of_bounds() {
    let bmp = Bitmap::decode_bmp(&make_bmp(4, 4, false, 24, |x, y| {
        (u8::try_from(x).unwrap(), u8::try_from(y).unwrap(), 0, 255)
    }))
    .unwrap();
    let cut = bmp.cut(1, 1, 2, 2).unwrap();
    assert_eq!(cut.width, 2);
    assert_eq!(
        cut.pixel(0, 0),
        Some(Pixel {
            r: 1,
            g: 1,
            b: 0,
            a: 255
        })
    );
    assert_eq!(
        cut.pixel(1, 1),
        Some(Pixel {
            r: 2,
            g: 2,
            b: 0,
            a: 255
        })
    );
    assert!(bmp.cut(3, 3, 2, 2).is_none());
    assert!(bmp.cut(0, 0, 0, 1).is_none());
    assert!(bmp.cut(4, 0, 1, 1).is_none());
}

#[test]
fn new_validates_pixel_count() {
    assert!(Bitmap::new(2, 2, vec![Pixel::default(); 3]).is_err());
    assert!(Bitmap::new(2, 2, vec![Pixel::default(); 4]).is_ok());
    assert!(Bitmap::new(4097, 1, Vec::new()).is_err());
}
