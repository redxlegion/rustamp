#![allow(missing_docs)]

use std::io::Cursor;
use std::io::Write;

use wa_skin::{
    Archive, ClassicSkin, ModernSkin, Pixel, Skin, SkinError, assemble_modern,
    assemble_modern_bounded, load,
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

fn png_rgba(width: u32, height: u32, pixel: impl Fn(u32, u32) -> (u8, u8, u8, u8)) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let (r, g, b, a) = pixel(x, y);
                data.extend_from_slice(&[r, g, b, a]);
            }
        }
        writer.write_image_data(&data).unwrap();
    }
    buf
}

/// A PNG whose header announces an image of the given size.
///
/// The image data is empty: the header alone is enough to make a decoder
/// allocate the pixel buffer.
fn png_with_dimensions(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // 8 bits per channel, truecolour, deflate, adaptive filtering, no
    // interlacing.
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_chunk(&mut out, *b"IHDR", &header);
    png_chunk(&mut out, *b"IDAT", &[]);
    png_chunk(&mut out, *b"IEND", &[]);
    out
}

/// Appends a PNG chunk with its length and its checksum.
fn png_chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let mut checked = Vec::with_capacity(4 + data.len());
    checked.extend_from_slice(&kind);
    checked.extend_from_slice(data);
    out.extend_from_slice(&crc32(&checked).to_be_bytes());
}

/// The CRC-32 of a PNG chunk, as the format defines it.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = if crc & 1 == 1 { 0xEDB8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

fn skin_xml(window: &str) -> String {
    format!("<Skin><Windows><Window file=\"{window}\"/></Windows></Skin>")
}

fn window_xml(inner: &str) -> String {
    format!("<Window>{inner}</Window>")
}

fn modern_skin(xml: &str, window: &str, background: Option<(&str, Vec<u8>)>) -> ModernSkin {
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        ("main.xml", window_xml(window).into_bytes()),
    ];
    if let Some((name, data)) = background {
        entries.push((name, data));
    }
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();
    let _ = xml;
    assemble_modern(&archive).unwrap()
}

#[test]
fn modern_skin_extracts_background_bmp() {
    let red = bmp24(4, 2, |_x, _y| (200, 30, 30));
    let skin = modern_skin(
        "",
        "<Background image=\"background.bmp\"/>",
        Some(("background.bmp", red)),
    );
    let background = skin.background().expect("background");
    assert_eq!((background.width, background.height), (4, 2));
    assert_eq!(
        background.pixels[0],
        Pixel {
            r: 200,
            g: 30,
            b: 30,
            a: 255
        }
    );
    assert!(!skin.scripts_ignored());
    assert_eq!(skin.defects(), []);
}

#[test]
fn modern_skin_normalizes_image_paths() {
    let blue = bmp24(2, 1, |_x, _y| (30, 30, 200));
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"images/background.bmp\"/>").into_bytes(),
        ),
        ("images/background.bmp", blue),
    ];
    let bytes = make_zip(&named(std::mem::take(&mut entries)));
    let archive = Archive::open(&bytes).unwrap();
    let skin = assemble_modern(&archive).unwrap();
    assert_eq!(skin.background().unwrap().pixels[0].b, 200);
}

#[test]
fn modern_skin_rejects_traversal_background_path() {
    let evil = bmp24(2, 1, |_x, _y| (1, 2, 3));
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"../evil.bmp\"/>").into_bytes(),
        ),
        ("evil.bmp", evil),
    ];
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();
    let result = assemble_modern(&archive);
    assert!(result.is_err());
}

#[test]
fn modern_skin_detects_scripts() {
    let red = bmp24(2, 1, |_x, _y| (200, 30, 30));
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        (
            "skin.xml",
            "<Skin><Scripts><Script>doSomething()</Script></Scripts><Windows><Window file=\"main.xml\"/></Windows></Skin>"
                .as_bytes()
                .to_vec(),
        ),
        ("main.xml", window_xml("<Background image=\"background.bmp\"/>").into_bytes()),
        ("background.bmp", red),
    ];
    let bytes = make_zip(&named(std::mem::take(&mut entries)));
    let archive = Archive::open(&bytes).unwrap();
    let skin = assemble_modern(&archive).unwrap();
    assert!(skin.scripts_ignored());
    assert!(skin.defects().iter().any(|d| d.message.contains("script")));
}

#[test]
fn modern_skin_detects_m_file_scripts() {
    let red = bmp24(2, 1, |_x, _y| (200, 30, 30));
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"background.bmp\"/>").into_bytes(),
        ),
        ("background.bmp", red),
        ("script.m", b"fun doSomething() end".to_vec()),
    ];
    let bytes = make_zip(&named(std::mem::take(&mut entries)));
    let archive = Archive::open(&bytes).unwrap();
    let skin = assemble_modern(&archive).unwrap();
    assert!(skin.scripts_ignored());
    assert!(skin.defects().iter().any(|d| d.message.contains("script")));
}

#[test]
fn modern_skin_records_unknown_elements() {
    let red = bmp24(2, 1, |_x, _y| (200, 30, 30));
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"background.bmp\"/><Frobnicate/>").into_bytes(),
        ),
        ("background.bmp", red),
    ];
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();
    let skin = assemble_modern(&archive).unwrap();
    assert!(
        skin.defects()
            .iter()
            .any(|d| d.message.contains("Frobnicate"))
    );
    assert!(skin.background().is_some());
}

#[test]
fn modern_skin_missing_background_is_unsupported() {
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        ("main.xml", window_xml("<Layout/>").into_bytes()),
    ];
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();
    let result = assemble_modern(&archive);
    assert!(result.is_err());
}

#[test]
fn modern_skin_decodes_png_background() {
    let png = png_rgba(2, 1, |_x, _y| (10, 20, 30, 255));
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"background.png\"/>").into_bytes(),
        ),
        ("background.png", png),
    ];
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();
    let skin = assemble_modern(&archive).unwrap();
    let background = skin.background().expect("background");
    assert_eq!((background.width, background.height), (2, 1));
    assert_eq!(
        background.pixels[0],
        Pixel {
            r: 10,
            g: 20,
            b: 30,
            a: 255
        }
    );
}

#[test]
fn a_skin_whose_images_exceed_the_pixel_budget_is_rejected() {
    let background = png_rgba(2, 1, |_x, _y| (10, 20, 30, 255));
    // Two images of 4x4 pixels: the budget of 20 pixels holds the first and
    // not the second.
    let small = png_rgba(4, 4, |_x, _y| (1, 2, 3, 255));
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml(
                "<Background image=\"background.png\"/><Image image=\"one.png\"/><Image image=\"two.png\"/>",
            )
            .into_bytes(),
        ),
        ("background.png", background),
        ("one.png", small.clone()),
        ("two.png", small),
    ];
    let bytes = make_zip(&named(std::mem::take(&mut entries)));
    let archive = Archive::open(&bytes).unwrap();

    // The background (2 pixels) and the first image (16 pixels) fit into a
    // budget of 20 pixels; the second image does not.
    let error = assemble_modern_bounded(&archive, 20).expect_err("the skin must be rejected");
    assert!(
        matches!(
            error,
            SkinError::TooManyPixels {
                pixels: 16,
                limit: 20
            }
        ),
        "unexpected error: {error}"
    );

    // With a budget that holds all three images, the skin loads.
    let skin = assemble_modern_bounded(&archive, 64).expect("the skin loads");
    assert!(skin.background().is_some());
}

#[test]
fn a_png_that_announces_a_huge_image_is_refused_before_it_is_decoded() {
    let background = png_rgba(2, 1, |_x, _y| (10, 20, 30, 255));
    let huge = png_with_dimensions(8_192, 8_192);
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"background.png\"/><Image image=\"huge.png\"/>")
                .into_bytes(),
        ),
        ("background.png", background),
        ("huge.png", huge),
    ];
    let bytes = make_zip(&named(std::mem::take(&mut entries)));
    let archive = Archive::open(&bytes).unwrap();

    let skin = assemble_modern(&archive).expect("the skin still loads");
    assert!(
        skin.defects()
            .iter()
            .any(|defect| defect.message.contains("exceeds")),
        "the huge image was not refused: {:?}",
        skin.defects()
    );
}

#[test]
fn modern_skin_collects_static_images() {
    let extra = bmp24(3, 2, |_x, _y| (50, 60, 70));
    let red = bmp24(2, 1, |_x, _y| (200, 30, 30));
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"background.bmp\"/><Image image=\"extra.bmp\"/>")
                .into_bytes(),
        ),
        ("background.bmp", red),
        ("extra.bmp", extra),
    ];
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();
    let skin = assemble_modern(&archive).unwrap();
    let image = skin.image("extra.bmp").expect("extra image");
    assert_eq!((image.width, image.height), (3, 2));
}

#[test]
fn skin_load_dispatches_modern_skins() {
    let red = bmp24(2, 1, |_x, _y| (200, 30, 30));
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("skin.xml", skin_xml("main.xml").into_bytes()),
        (
            "main.xml",
            window_xml("<Background image=\"background.bmp\"/>").into_bytes(),
        ),
        ("background.bmp", red),
    ];
    let bytes = make_zip(&named(entries));
    let skin = load(&bytes).unwrap();
    match skin {
        Skin::Modern(modern) => assert!(modern.background().is_some()),
        Skin::Classic(_) => panic!("expected modern skin"),
    }
}

#[test]
fn skin_load_still_dispatches_classic_skins() {
    let bytes = bmp24(2, 1, |_x, _y| (200, 30, 30));
    let entries: Vec<(&str, Vec<u8>)> = vec![("main.bmp", bytes)];
    let zip = make_zip(&named(entries));
    let skin = load(&zip).unwrap();
    match skin {
        Skin::Classic(classic) => assert!(classic.sprite("main.bmp").is_some()),
        Skin::Modern(_) => panic!("expected classic skin"),
    }
}

#[test]
fn modern_skin_struct_is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ModernSkin>();
    assert_send_sync::<ClassicSkin>();
}
