//! Modern-skin backdrop rendering: the background image is drawn first,
//! then classic widgets draw on top.

#![allow(missing_docs)]

use std::io::Write as _;

use wa_skin::load;
use wa_ui::{ActiveSkin, Color, SoftwareCanvas, draw_backdrop};

/// Encodes a 24-bit bottom-up BMP whose pixels come from `pixel(x, y)` in
/// top-down coordinates.
fn bmp24(width: u32, height: u32, pixel: impl Fn(u32, u32) -> (u8, u8, u8)) -> Vec<u8> {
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

fn make_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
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

fn modern_skin_with_background(
    width: u32,
    height: u32,
    pixel: impl Fn(u32, u32) -> (u8, u8, u8),
    extra_xml: &str,
) -> ActiveSkin {
    let mut skin_xml = String::from("<Skin>");
    skin_xml.push_str(extra_xml);
    skin_xml.push_str("<Windows><Window file=\"main.xml\"/></Windows></Skin>");
    let entries = [
        ("skin.xml".to_string(), skin_xml.into_bytes()),
        (
            "main.xml".to_string(),
            "<Window><Background file=\"bg.bmp\"/></Window>"
                .as_bytes()
                .to_vec(),
        ),
        ("bg.bmp".to_string(), bmp24(width, height, pixel)),
    ];
    let skin = load(&make_zip(&entries)).expect("synthetic modern skin loads");
    ActiveSkin::from_skin(skin)
}

#[test]
fn draw_backdrop_paints_background_colour() {
    let skin = modern_skin_with_background(2, 2, |_, _| (200, 30, 10), "");
    let mut canvas = SoftwareCanvas::new(4, 4);
    assert!(draw_backdrop(&mut canvas, &skin));
    assert_eq!(canvas.pixel(0, 0), Some(Color::rgb(200, 30, 10)));
    assert_eq!(canvas.pixel(3, 3), Some(Color::rgb(200, 30, 10)));
}

#[test]
fn draw_backdrop_without_backdrop_returns_false_and_leaves_canvas() {
    let skin = ActiveSkin::builtin();
    let mut canvas = SoftwareCanvas::new(4, 4);
    assert!(!draw_backdrop(&mut canvas, &skin));
    assert_eq!(canvas.pixel(0, 0), Some(Color::rgba(0, 0, 0, 0)));
}

#[test]
fn draw_backdrop_scales_differing_aspect_ratio_without_panicking() {
    let skin = modern_skin_with_background(
        4,
        1,
        |x, _| (u8::try_from(x).unwrap_or(0).saturating_mul(40), 0, 0),
        "",
    );
    let mut canvas = SoftwareCanvas::new(8, 8);
    assert!(draw_backdrop(&mut canvas, &skin));
    // Nearest-neighbour: source column 0 covers destination columns 0-1.
    assert_eq!(canvas.pixel(0, 0), Some(Color::rgb(0, 0, 0)));
    assert_eq!(canvas.pixel(2, 0), Some(Color::rgb(40, 0, 0)));
}

#[test]
fn draw_backdrop_with_script_defect_still_draws() {
    let skin = modern_skin_with_background(
        2,
        2,
        |_, _| (10, 200, 30),
        "<Scripts><Script>doSomething()</Script></Scripts>",
    );
    let mut canvas = SoftwareCanvas::new(2, 2);
    assert!(draw_backdrop(&mut canvas, &skin));
    assert_eq!(canvas.pixel(1, 1), Some(Color::rgb(10, 200, 30)));
}
