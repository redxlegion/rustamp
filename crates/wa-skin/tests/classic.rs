#![allow(missing_docs)]

use std::io::Cursor;
use std::io::Write;

use wa_skin::{
    Archive, Pedit, Pixel, Skin, SkinError, VisColor, assemble_classic, assemble_classic_bounded,
    load,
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

#[test]
fn a_classic_skin_whose_sprites_exceed_the_pixel_budget_is_rejected() {
    let sprite = bmp24(4, 4, |_x, _y| (10, 20, 30));
    let entries: Vec<(&str, Vec<u8>)> = vec![("main.bmp", sprite.clone()), ("other.bmp", sprite)];
    let bytes = make_zip(&named(entries));
    let archive = Archive::open(&bytes).unwrap();

    // The first sprite (16 pixels) fits into a budget of 20 pixels, the
    // second one does not.
    let error = assemble_classic_bounded(&archive, 20).expect_err("the skin must be rejected");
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

    // With a budget that holds both sprites, the skin loads.
    let skin = assemble_classic_bounded(&archive, 64).expect("the skin loads");
    assert_eq!(skin.sprites().count(), 2);
}

#[test]
fn pedit_parses_text_font_and_window_keys() {
    let parsed = Pedit::parse("text0 = Hello\ntext1font = 2\nwindow = 1\n");
    assert_eq!(parsed.text(0), Some("Hello"));
    assert_eq!(parsed.text(1), None);
    assert_eq!(parsed.fonts[1], 2);
    assert_eq!(parsed.window, Some(true));
}

#[test]
fn pedit_skips_malformed_and_unknown_lines() {
    let parsed = Pedit::parse("garbage line without =\ntext0font = 1\nbogus = x\n");
    assert_eq!(parsed.text(0), None);
    assert_eq!(parsed.fonts[0], 1);
    assert_eq!(parsed.window, None);
}

#[test]
fn pedit_clamps_font_values_to_range() {
    let parsed = Pedit::parse("text0font = 7\ntext1font = 99\n");
    assert_eq!(parsed.fonts[0], 3);
    assert_eq!(parsed.fonts[1], 3);
}

#[test]
fn pedit_rejects_out_of_range_indices() {
    let parsed = Pedit::parse("text10 = nope\ntext7 = last\n");
    assert_eq!(parsed.text(7), Some("last"));
    for index in 0..8 {
        if index != 7 {
            assert_eq!(parsed.text(index), None);
        }
    }
}

#[test]
fn pedit_text_accessor_bounds() {
    let parsed = Pedit::parse("text0 = first\n");
    assert_eq!(parsed.text(0), Some("first"));
    assert_eq!(parsed.text(7), None);
    assert_eq!(parsed.text(8), None);
}

#[test]
fn viscolor_parses_rgb_lines() {
    let parsed = VisColor::parse("viscolor0 = 255,0,0\nviscolor1 = 0,128,255\n");
    assert_eq!(parsed.colors.len(), 2);
    assert_eq!(
        parsed.colors[0],
        Pixel {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        }
    );
    assert_eq!(
        parsed.colors[1],
        Pixel {
            r: 0,
            g: 128,
            b: 255,
            a: 255,
        }
    );
}

#[test]
fn viscolor_stores_black_for_malformed_lines() {
    let parsed = VisColor::parse("viscolor0 = not,a,color\n");
    assert_eq!(parsed.colors.len(), 1);
    assert_eq!(
        parsed.colors[0],
        Pixel {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        }
    );
}

#[test]
fn viscolor_empty_input_gives_empty_colors() {
    let parsed = VisColor::parse("");
    assert_eq!(parsed.colors.len(), 0);
}

#[test]
fn assemble_classic_indexes_sprites_case_insensitively() {
    let archive = Archive::open(&make_zip(&named(vec![
        (
            "Main.BMP",
            bmp24(2, 2, |x, y| {
                (
                    u8::try_from(x).unwrap() * 40,
                    u8::try_from(y).unwrap() * 40,
                    0,
                )
            }),
        ),
        ("text.bmp", bmp24(1, 1, |_, _| (9, 9, 9))),
    ])))
    .unwrap();
    let skin = assemble_classic(&archive).unwrap();
    assert_eq!(skin.sprites().count(), 2);
    assert!(skin.sprite("main.bmp").is_some());
    assert!(skin.sprite("MAIN.BMP").is_some());
    assert!(skin.sprite("missing.bmp").is_none());
    let cut = skin.cut("main.bmp", 0, 0, 1, 1).unwrap();
    assert_eq!(cut.width, 1);
    assert_eq!(cut.height, 1);
}

#[test]
fn assemble_classic_collects_bmpskn_masks_by_window() {
    let archive = Archive::open(&make_zip(&named(vec![
        ("main.bmpskn", bmp24(2, 1, |_, _| (255, 0, 255))),
        ("main.bmp", bmp24(1, 1, |_, _| (1, 2, 3))),
    ])))
    .unwrap();
    let skin = assemble_classic(&archive).unwrap();
    assert!(skin.mask("main").is_some());
    assert!(skin.mask("MAIN").is_some());
    assert!(skin.mask("eq").is_none());
}

#[test]
fn assemble_classic_without_any_sprite_is_a_hard_error() {
    let archive = Archive::open(&make_zip(&named(vec![(
        "notes.txt",
        b"not a skin".to_vec(),
    )])))
    .unwrap();
    let error = assemble_classic(&archive).expect_err("a sprite-less archive must not load");
    assert!(
        matches!(error, wa_skin::SkinError::Unsupported(_)),
        "{error}"
    );
}

#[test]
fn assemble_classic_malformed_bmp_becomes_defect_not_error() {
    let archive = Archive::open(&make_zip(&named(vec![
        ("bad.bmp", vec![1, 2, 3]),
        ("good.bmp", bmp24(1, 1, |_, _| (1, 2, 3))),
    ])))
    .unwrap();
    let skin = assemble_classic(&archive).unwrap();
    assert!(skin.sprite("bad.bmp").is_none());
    assert!(skin.sprite("good.bmp").is_some());
    assert_eq!(skin.defects().len(), 1);
    assert_eq!(skin.defects()[0].path, "bad.bmp");
}

#[test]
fn assemble_classic_missing_pedit_gives_empty_pedit() {
    let archive = Archive::open(&make_zip(&named(vec![(
        "main.bmp",
        bmp24(1, 1, |_, _| (0, 0, 0)),
    )])))
    .unwrap();
    let skin = assemble_classic(&archive).unwrap();
    assert_eq!(skin.pedit().text(0), None);
    assert_eq!(skin.pedit().window, None);
}

#[test]
fn load_round_trip_classic_skin() {
    let bytes = make_zip(&named(vec![
        (
            "main.bmp",
            bmp24(275, 116, |x, y| {
                (
                    u8::try_from(x % 256).unwrap(),
                    u8::try_from(y % 256).unwrap(),
                    0,
                )
            }),
        ),
        ("pledit.txt", b"text0 = Hello\nwindow = 1\n".to_vec()),
        ("viscolor.txt", b"viscolor0 = 10,20,30\n".to_vec()),
    ]));
    let skin = load(&bytes).unwrap();
    assert!(skin.is_classic());
    let Skin::Classic(classic) = skin else {
        panic!("expected classic skin");
    };
    assert_eq!(classic.defects(), []);
    assert!(classic.sprite("main.bmp").is_some());
    assert_eq!(classic.pedit().text(0), Some("Hello"));
    assert_eq!(classic.pedit().window, Some(true));
    assert_eq!(classic.viscolor().colors.len(), 1);
}
