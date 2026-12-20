//! Canvas, rasteriser and snapshot behaviour.

use wa_ui::{Canvas, Color, Rect, SoftwareCanvas, Sprite, encode_png};

fn canvas(width: u32, height: u32) -> SoftwareCanvas {
    let mut canvas = SoftwareCanvas::new(width, height);
    canvas.clear(Color::rgb(0, 0, 0));
    canvas
}

#[test]
fn filling_a_rect_only_touches_its_pixels() {
    let mut canvas = canvas(16, 16);
    let background = canvas.pixels().to_vec();

    canvas.fill_rect(Rect::new(4, 4, 4, 4), Color::rgb(255, 0, 0));

    let mut changed = 0;
    for y in 0..16 {
        for x in 0..16 {
            let index = (y * 16 + x) * 4;
            let pixel = &canvas.pixels()[index..index + 4];
            if pixel != &background[index..index + 4] {
                changed += 1;
                assert_eq!(
                    pixel,
                    [255, 0, 0, 255],
                    "pixel ({x}, {y}) has the wrong colour"
                );
            }
        }
    }

    assert_eq!(changed, 16, "exactly the 4x4 rectangle must change");
}

#[test]
fn drawing_outside_the_canvas_is_clipped() {
    let mut canvas = canvas(16, 16);
    let background = canvas.pixels().to_vec();

    // Partly outside: only the visible quarter is filled.
    canvas.fill_rect(Rect::new(-8, -8, 16, 16), Color::rgb(0, 255, 0));
    // Entirely outside: nothing happens, and nothing panics.
    canvas.fill_rect(Rect::new(100, 100, 8, 8), Color::rgb(0, 0, 255));
    canvas.fill_rect(Rect::new(-64, 4, 32, 8), Color::rgb(0, 0, 255));

    assert_eq!(
        canvas.pixel(0, 0),
        Some(Color::rgb(0, 255, 0)),
        "the visible corner must be filled"
    );
    assert_eq!(canvas.pixel(8, 8), Some(Color::rgb(0, 0, 0)));
    assert_eq!(
        canvas.pixels().len(),
        background.len(),
        "the framebuffer must not change size"
    );

    let mut changed = 0;
    for y in 0..16 {
        for x in 0..16 {
            let index = (y * 16 + x) * 4;
            if canvas.pixels()[index..index + 4] != background[index..index + 4] {
                changed += 1;
            }
        }
    }
    assert_eq!(changed, 64, "only the visible 8x8 corner may change");
}

#[test]
fn blending_uses_source_alpha() {
    let mut canvas = SoftwareCanvas::new(4, 4);
    canvas.clear(Color::rgb(0, 0, 255));

    canvas.blend_rect(Rect::new(0, 0, 4, 4), Color::rgba(255, 0, 0, 128));

    let blended = canvas.pixel(1, 1).expect("pixel");
    // out = (src * a + dst * (255 - a) + 127) / 255
    assert!(
        (i16::from(blended.r) - 128).abs() <= 2,
        "red channel {blended:?}"
    );
    assert_eq!(blended.g, 0, "green channel {blended:?}");
    assert!(
        (i16::from(blended.b) - 127).abs() <= 2,
        "blue channel {blended:?}"
    );
    assert_eq!(blended.a, 255, "the surface stays opaque");
}

#[test]
fn blitting_copies_a_sprite_and_skips_transparent_pixels() {
    let mut canvas = canvas(8, 8);
    let sprite = Sprite::from_fn(2, 2, |x, y| {
        if x == 0 && y == 0 {
            Color::rgba(255, 255, 255, 0)
        } else {
            Color::rgb(255, 255, 0)
        }
    });

    canvas.blit(&sprite, Rect::new(2, 2, 2, 2));

    assert_eq!(
        canvas.pixel(2, 2),
        Some(Color::rgb(0, 0, 0)),
        "a fully transparent sprite pixel must leave the canvas untouched"
    );
    assert_eq!(canvas.pixel(3, 2), Some(Color::rgb(255, 255, 0)));
    assert_eq!(canvas.pixel(2, 3), Some(Color::rgb(255, 255, 0)));
    assert_eq!(canvas.pixel(3, 3), Some(Color::rgb(255, 255, 0)));
    assert_eq!(canvas.pixel(1, 1), Some(Color::rgb(0, 0, 0)));
}

#[test]
fn text_renders_the_expected_glyph_shape() {
    let mut canvas = canvas(64, 16);

    canvas.draw_text(0, 0, "A", Color::rgb(255, 255, 255), 1);

    let lit = (0..16)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .filter(|(x, y)| canvas.pixel(*x, *y) == Some(Color::rgb(255, 255, 255)))
        .count();

    assert!(lit > 0, "the glyph must draw something");
    assert!(lit < 64, "the glyph must not fill its whole box");
    assert_eq!(
        canvas.pixel(40, 4),
        Some(Color::rgb(0, 0, 0)),
        "text must not run past the string it was given"
    );
}

#[test]
fn scaled_text_uses_the_scale_factor() {
    let mut small = canvas(64, 32);
    small.draw_text(0, 0, "A", Color::rgb(255, 255, 255), 1);
    let small_lit = (0..32)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .filter(|(x, y)| small.pixel(*x, *y) == Some(Color::rgb(255, 255, 255)))
        .count();

    let mut large = canvas(64, 32);
    large.draw_text(0, 0, "A", Color::rgb(255, 255, 255), 2);
    let large_lit = (0..32)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .filter(|(x, y)| large.pixel(*x, *y) == Some(Color::rgb(255, 255, 255)))
        .count();

    assert_eq!(
        large_lit,
        small_lit * 4,
        "a 2x scale must cover four times the pixels"
    );
}

#[test]
fn scaling_duplicates_pixels_exactly() {
    let mut canvas = canvas(4, 4);
    canvas.fill_rect(Rect::new(0, 0, 2, 2), Color::rgb(255, 0, 0));
    canvas.fill_rect(Rect::new(2, 2, 2, 2), Color::rgb(0, 0, 255));

    let scaled = canvas.scale(2);

    assert_eq!(scaled.width(), 8);
    assert_eq!(scaled.height(), 8);
    for y in 0..8_u32 {
        for x in 0..8_u32 {
            let source = canvas.pixel(x / 2, y / 2).expect("source pixel");
            assert_eq!(
                scaled.pixel(x, y),
                Some(source),
                "scaled pixel ({x}, {y}) must copy ({}, {})",
                x / 2,
                y / 2
            );
        }
    }
}

#[test]
fn scaling_by_zero_or_one_is_safe() {
    let canvas = canvas(4, 4);

    assert_eq!(canvas.scale(1).pixels(), canvas.pixels());
    assert_eq!(canvas.scale(0).width(), 0);
    assert_eq!(canvas.scale(0).height(), 0);
}

#[test]
fn rect_intersection_and_containment() {
    let rect = Rect::new(4, 4, 8, 8);

    assert!(rect.contains(4, 4));
    assert!(rect.contains(11, 11));
    assert!(!rect.contains(12, 8));
    assert!(!rect.contains(3, 4));

    assert_eq!(
        rect.intersect(&Rect::new(8, 8, 8, 8)),
        Some(Rect::new(8, 8, 4, 4))
    );
    assert_eq!(rect.intersect(&Rect::new(20, 20, 4, 4)), None);
    assert!(Rect::new(0, 0, 0, 5).is_empty());
    assert!(Rect::new(0, 0, 5, -1).is_empty());
}

#[test]
fn sprites_expose_their_pixels() {
    let sprite = Sprite::solid(3, 2, Color::rgb(1, 2, 3));

    assert_eq!(sprite.pixel(0, 0), Some(Color::rgb(1, 2, 3)));
    assert_eq!(sprite.pixel(2, 1), Some(Color::rgb(1, 2, 3)));
    assert_eq!(sprite.pixel(3, 0), None);
    assert_eq!(sprite.pixel(0, 2), None);
    assert_eq!(sprite.pixels.len(), 6);
}

#[test]
fn png_encoding_round_trips() {
    let mut canvas = canvas(8, 4);
    canvas.fill_rect(Rect::new(0, 0, 4, 4), Color::rgb(255, 128, 0));

    let bytes = encode_png(&canvas).expect("encode");
    assert!(
        bytes.starts_with(&[0x89, b'P', b'N', b'G']),
        "PNG signature"
    );

    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("header");
    let info = reader.info();
    assert_eq!(info.width, 8);
    assert_eq!(info.height, 4);

    let mut buffer = vec![0_u8; reader.output_buffer_size().expect("size")];
    let frame = reader.next_frame(&mut buffer).expect("frame");
    let pixels = &buffer[..frame.buffer_size()];

    // The filled rectangle covers x = 0..4 on every row; x = 5 stays black.
    assert_eq!(&pixels[0..4], &[255, 128, 0, 255]);
    assert_eq!(&pixels[(5 * 4)..(5 * 4 + 4)], &[0, 0, 0, 255]);
}
