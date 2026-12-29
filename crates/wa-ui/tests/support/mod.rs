//! Shared helpers for the interface tests.

#![allow(missing_docs)]

use std::io::Write as _;

/// Encodes a 24-bit bottom-up BMP whose pixels come from `pixel(x, y)` in
/// top-down coordinates.
pub fn bmp24(width: u32, height: u32, pixel: impl Fn(u32, u32) -> (u8, u8, u8)) -> Vec<u8> {
    let row_bytes = usize::try_from(width).unwrap_or(0) * 3;
    let padding = (4 - row_bytes % 4) % 4;
    let image_size = (row_bytes + padding) * usize::try_from(height).unwrap_or(0);
    let file_size = 54 + image_size;
    let mut bytes = Vec::with_capacity(file_size);
    bytes.extend_from_slice(b"BM");
    bytes.extend_from_slice(&u32::try_from(file_size).unwrap_or(0).to_le_bytes());
    bytes.extend_from_slice(&[0, 0, 0, 0]);
    bytes.extend_from_slice(&54_u32.to_le_bytes());
    bytes.extend_from_slice(&40_u32.to_le_bytes());
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&24_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(image_size).unwrap_or(0).to_le_bytes());
    bytes.extend_from_slice(&[0; 16]);
    for y in (0..height).rev() {
        for x in 0..width {
            let (r, g, b) = pixel(x, y);
            bytes.extend_from_slice(&[b, g, r]);
        }
        bytes.extend(std::iter::repeat_n(0, padding));
    }
    bytes
}

/// Packs the entries into a zip archive, the way a skin file stores them.
pub fn make_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut archive = zip::ZipWriter::new(&mut cursor);
        for (name, bytes) in entries {
            archive
                .start_file(name, zip::write::FileOptions::<'_, '_, ()>::default())
                .expect("start file");
            archive.write_all(bytes).expect("write entry");
        }
        archive.finish().expect("finish archive");
    }
    cursor.into_inner()
}
