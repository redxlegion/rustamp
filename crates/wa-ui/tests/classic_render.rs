//! Classic-skin rendering: shape ops, scaled blits, and sprite-driven
//! window rendering on top of the palette fallback.

#![allow(missing_docs)]

use std::path::PathBuf;
use std::time::Duration;

use wa_core::{Pan, PlaybackState, StreamFormat, Volume};
use wa_player::{PlayerStatus, RepeatMode};
use wa_skin::{FontKind, load};
use wa_ui::{
    ActiveSkin, Canvas, Color, MAIN_WINDOW_SIZE, Rect, ScaledCanvas, Shape, Skin, SoftwareCanvas,
    Sprite, UiModel, draw_sprite_text, render_main,
};

mod support;
use support::{bmp24, make_zip};

fn status() -> PlayerStatus {
    PlayerStatus {
        state: PlaybackState::Playing,
        position: Duration::from_secs(65),
        duration: Some(Duration::from_secs(180)),
        track: None,
        track_path: Some(PathBuf::from("/music/fixture.wav")),
        current_index: Some(0),
        playlist_length: 1,
        queue_length: 0,
        repeat: RepeatMode::Off,
        shuffle: false,
        volume: Volume::UNITY,
        pan: Pan::CENTER,
        output: StreamFormat::new(48_000, 2).expect("valid format"),
        output_description: "null sink".to_owned(),
        track_rate: 44_100,
        bitrate: Some(320_000),
    }
}

fn model() -> UiModel {
    UiModel::new(status())
}

fn classic_skin(entries: &[(String, Vec<u8>)]) -> ActiveSkin {
    let bytes = make_zip(entries);
    let skin = load(&bytes).expect("synthetic classic skin loads");
    ActiveSkin::from_skin(skin)
}

#[test]
fn shape_rect_is_a_noop() {
    let mut canvas = SoftwareCanvas::new(4, 4);
    canvas.fill_rect(Rect::new(0, 0, 4, 4), Color::rgb(1, 2, 3));
    canvas.apply_shape(&Shape::Rect);
    assert_eq!(canvas.pixel(0, 0), Some(Color::rgb(1, 2, 3)));
    assert_eq!(canvas.pixel(3, 3), Some(Color::rgb(1, 2, 3)));
}

#[test]
fn shape_ellipse_clears_the_corners() {
    let mut canvas = SoftwareCanvas::new(10, 10);
    canvas.fill_rect(Rect::new(0, 0, 10, 10), Color::rgb(9, 9, 9));
    canvas.apply_shape(&Shape::Ellipse);
    assert_eq!(canvas.pixel(0, 0).map(|p| p.a), Some(0));
    assert_eq!(canvas.pixel(5, 5).map(|p| p.a), Some(255));
}

#[test]
fn shape_mask_clears_non_masked_pixels() {
    let mut canvas = SoftwareCanvas::new(2, 2);
    canvas.fill_rect(Rect::new(0, 0, 2, 2), Color::rgb(9, 9, 9));
    canvas.apply_shape(&Shape::Mask(vec![true, false, false, true]));
    assert_eq!(canvas.pixel(0, 0).map(|p| p.a), Some(255));
    assert_eq!(canvas.pixel(1, 0).map(|p| p.a), Some(0));
    assert_eq!(canvas.pixel(0, 1).map(|p| p.a), Some(0));
    assert_eq!(canvas.pixel(1, 1).map(|p| p.a), Some(255));
}

#[test]
fn shape_mask_larger_than_surface_is_clipped() {
    let mut canvas = SoftwareCanvas::new(2, 1);
    canvas.fill_rect(Rect::new(0, 0, 2, 1), Color::rgb(9, 9, 9));
    canvas.apply_shape(&Shape::Mask(vec![true, false, true, true]));
    assert_eq!(canvas.pixel(0, 0).map(|p| p.a), Some(255));
    assert_eq!(canvas.pixel(1, 0).map(|p| p.a), Some(0));
}

#[test]
fn shape_mask_smaller_than_surface_clears_the_rest() {
    let mut canvas = SoftwareCanvas::new(3, 1);
    canvas.fill_rect(Rect::new(0, 0, 3, 1), Color::rgb(9, 9, 9));
    canvas.apply_shape(&Shape::Mask(vec![true, true]));
    assert_eq!(canvas.pixel(0, 0).map(|p| p.a), Some(255));
    assert_eq!(canvas.pixel(1, 0).map(|p| p.a), Some(255));
    assert_eq!(canvas.pixel(2, 0).map(|p| p.a), Some(0));
}

#[test]
fn scaled_canvas_blit_records_one_blit() {
    struct RecordingCanvas {
        blits: Vec<(u32, u32)>,
    }
    impl Canvas for RecordingCanvas {
        fn size(&self) -> (u32, u32) {
            (100, 100)
        }
        fn clear(&mut self, _color: Color) {}
        fn fill_rect(&mut self, _rect: Rect, _color: Color) {}
        fn blend_rect(&mut self, _rect: Rect, _color: Color) {}
        fn blit(&mut self, source: &Sprite, _dest: Rect) {
            self.blits.push((source.width, source.height));
        }
        fn draw_text(&mut self, _x: i32, _y: i32, _text: &str, _color: Color, _scale: u32) {}
        fn clear_transparent(&mut self) {}
        fn apply_shape(&mut self, _shape: &Shape) {}
    }

    let sprite = Sprite::solid(2, 2, Color::rgb(1, 2, 3));
    let mut recording = RecordingCanvas { blits: Vec::new() };
    {
        let mut scaled = ScaledCanvas::new(&mut recording, 2);
        scaled.blit(&sprite, Rect::new(0, 0, 4, 4));
    }
    // The inner canvas receives the sprite scaled to the physical dest:
    // 4 logical pixels at scale 2 is 8 physical pixels.
    assert_eq!(recording.blits, vec![(8, 8)]);
}

#[test]
fn builtin_active_skin_renders_the_main_window() {
    let mut canvas = SoftwareCanvas::new(MAIN_WINDOW_SIZE.0, MAIN_WINDOW_SIZE.1);
    render_main(
        &mut canvas,
        &model(),
        &ActiveSkin::builtin(),
        1,
        true,
        false,
        None,
    );
    assert_eq!(canvas.width(), 275);
    assert_eq!(canvas.height(), 116);
    assert!(canvas.pixel(1, 1).is_some());
}

#[test]
fn classic_skin_main_bitmap_differs_from_palette_only() {
    // A main.bmp of the fixed 275x116 geometry with a single bright pixel at
    // (10, 10) renders on top of the palette background.
    // The bright pixel sits clear of the title bar's buttons, which the window
    // draws over the bitmap.
    let skin = classic_skin(&[(
        "main.bmp".to_owned(),
        bmp24(275, 116, |x, y| {
            if (x, y) == (100, 66) {
                (255, 0, 0)
            } else {
                (0, 0, 0)
            }
        }),
    )]);

    let mut canvas = SoftwareCanvas::new(275, 116);
    render_main(&mut canvas, &model(), &skin, 1, true, false, None);
    assert_eq!(canvas.pixel(100, 66), Some(Color::rgb(255, 0, 0)));
}

#[test]
fn missing_main_bitmap_falls_back_to_palette() {
    let skin = classic_skin(&[("titlebar.bmp".to_owned(), bmp24(275, 14, |_, _| (1, 2, 3)))]);

    let mut canvas = SoftwareCanvas::new(275, 116);
    render_main(&mut canvas, &model(), &skin, 1, true, false, None);
    let palette = Skin::builtin();
    assert_eq!(canvas.pixel(100, 60), Some(palette.background));
}

#[test]
fn wrong_geometry_main_bitmap_falls_back_to_palette() {
    // A main.bmp without the 275x116 layout geometry is not blitted; the
    // palette background draws instead.
    let skin = classic_skin(&[("main.bmp".to_owned(), bmp24(10, 10, |_, _| (255, 0, 0)))]);

    let mut canvas = SoftwareCanvas::new(275, 116);
    render_main(&mut canvas, &model(), &skin, 1, true, false, None);
    // The 10x10 sprite was not blitted anywhere; the palette background
    // shows instead of the sprite colour.
    assert_ne!(canvas.pixel(5, 5), Some(Color::rgb(255, 0, 0)));
    assert_eq!(canvas.pixel(100, 60), Some(Skin::builtin().background));
}

#[test]
fn bmpskn_mask_makes_outside_pixels_transparent() {
    // main.bmp fully red; main.bmpskn magenta (transparent key) everywhere
    // except a single opaque pixel at (10, 10).
    // The opaque pixel sits clear of the title bar's buttons, which the window
    // draws over the bitmap.
    let skin = classic_skin(&[
        ("main.bmp".to_owned(), bmp24(275, 116, |_, _| (255, 0, 0))),
        (
            "main.bmpskn".to_owned(),
            bmp24(275, 116, |x, y| {
                if (x, y) == (100, 66) {
                    (0, 0, 0)
                } else {
                    (255, 0, 255)
                }
            }),
        ),
    ]);

    let mut canvas = SoftwareCanvas::new(275, 116);
    render_main(&mut canvas, &model(), &skin, 1, true, false, None);
    // The mask is applied after drawing: outside the mask the pixel is
    // transparent, inside it the drawn sprite shows.
    assert_eq!(canvas.pixel(100, 66), Some(Color::rgb(255, 0, 0)));
    assert_eq!(canvas.pixel(0, 0).map(|color| color.a), Some(0));
}

#[test]
fn window_smaller_than_layout_is_clipped() {
    let skin = classic_skin(&[("main.bmp".to_owned(), bmp24(275, 116, |_, _| (255, 0, 0)))]);

    let mut canvas = SoftwareCanvas::new(100, 50);
    render_main(&mut canvas, &model(), &skin, 1, true, false, None);
    assert_eq!(canvas.pixel(5, 5), Some(Color::rgb(255, 0, 0)));
}

#[test]
fn sprite_font_draws_from_a_classic_skin() {
    let skin = classic_skin(&[(
        "text.bmp".to_owned(),
        bmp24(155, 18, |x, y| {
            // The sheet's top-left pixel is the background, so the ink of
            // the first cell starts one pixel in.
            if (1..5).contains(&x) && y < 6 {
                (255, 0, 0)
            } else {
                (0, 0, 0)
            }
        }),
    )]);
    let font = skin.sprite_font(FontKind::Text).expect("text font");
    let mut canvas = SoftwareCanvas::new(20, 10);
    let drawn = draw_sprite_text(&mut canvas, &font, 0, 0, "A", Color::rgb(0, 0, 255));
    assert_eq!(drawn, 1);
    // The glyph is drawn in the colour asked for, not in the sheet's own.
    assert_eq!(canvas.pixel(2, 2), Some(Color::rgb(0, 0, 255)));
    // The sheet's background is transparent, so the canvas keeps its own.
    assert_eq!(canvas.pixel(7, 0).map(|color| color.a), Some(0));
}

#[test]
fn active_skin_sprite_returns_none_for_missing_sprite() {
    let skin = ActiveSkin::builtin();
    assert_eq!(skin.sprite("main.bmp"), None);
    assert!(skin.classic().is_none());
    assert!(skin.modern().is_none());
}
