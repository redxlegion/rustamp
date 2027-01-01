//! Headless tests for the GPU canvas core: quad batching, sprite atlas
//! packing, and backend selection. No GPU is required.

#![allow(missing_docs)]

use wa_ui::gpu::{Atlas, Backend, BackendChoice, QuadBatch, choose_backend};
use wa_ui::{Color, Rect, Sprite};

fn solid(width: u32, height: u32, color: Color) -> Sprite {
    Sprite {
        width,
        height,
        pixels: vec![
            color;
            usize::try_from(width).unwrap_or(0) * usize::try_from(height).unwrap_or(0)
        ],
    }
}

#[test]
fn record_rect_records_one_quad_per_call() {
    let mut batch = QuadBatch::new();
    batch.record_rect(Rect::new(1, 2, 3, 4), Color::rgb(9, 8, 7));
    batch.record_rect(Rect::new(0, 0, 0, 5), Color::WHITE);
    assert_eq!(batch.quads().len(), 1);
    let quad = &batch.quads()[0];
    assert_eq!(quad.x, 1);
    assert_eq!(quad.y, 2);
    assert_eq!(quad.w, 3);
    assert_eq!(quad.h, 4);
    assert_eq!(quad.uv, None);
    assert_eq!(quad.color, Color::rgb(9, 8, 7));
}

#[test]
fn record_text_records_a_quad_per_set_pixel() {
    let mut batch = QuadBatch::new();
    batch.record_text("A", 0, 0, Color::WHITE, 1);
    let expected = wa_ui::font::glyph('A')
        .iter()
        .map(|bits| bits.count_ones())
        .sum::<u32>();
    assert_eq!(u32::try_from(batch.quads().len()).unwrap(), expected);
    batch.clear();
    assert_eq!(batch.quads().len(), 0);
}

#[test]
fn record_text_empty_records_nothing() {
    let mut batch = QuadBatch::new();
    batch.record_text("", 0, 0, Color::WHITE, 1);
    assert_eq!(batch.quads().len(), 0);
}

#[test]
fn record_sprite_returns_atlas_rect_and_records_quad() {
    let mut atlas = Atlas::new(64, 64);
    let mut batch = QuadBatch::new();
    let sprite = solid(4, 4, Color::rgb(1, 2, 3));
    let rect = batch
        .record_sprite(&sprite, Rect::new(10, 20, 4, 4), &mut atlas)
        .expect("sprite fits");
    assert!(atlas.contains(rect));
    assert_eq!(batch.quads().len(), 1);
    assert_eq!(
        batch.quads()[0].uv,
        Some((
            u32::try_from(rect.x).unwrap(),
            u32::try_from(rect.y).unwrap(),
            4,
            4,
        ))
    );
    assert_eq!((batch.quads()[0].x, batch.quads()[0].y), (10, 20));
}

#[test]
fn atlas_insert_is_content_addressed() {
    let mut atlas = Atlas::new(64, 64);
    let first = solid(4, 4, Color::rgb(1, 2, 3));
    let second = solid(4, 4, Color::rgb(1, 2, 3));
    let a = atlas.insert(&first).expect("first fits");
    let b = atlas.insert(&second).expect("second fits");
    assert_eq!(a, b);
}

#[test]
fn atlas_distinct_sprites_never_overlap() {
    let mut atlas = Atlas::new(64, 64);
    let mut rects = Vec::new();
    for index in 0..8_u8 {
        let sprite = solid(8, 8, Color::rgb(index, 0, 0));
        rects.push(atlas.insert(&sprite).expect("sprite fits"));
    }
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            let overlap = a.x < b.x + b.width
                && b.x < a.x + a.width
                && a.y < b.y + b.height
                && b.y < a.y + a.height;
            assert!(!overlap, "atlas rects {a:?} and {b:?} overlap");
        }
    }
}

#[test]
fn atlas_grows_past_its_initial_size() {
    let mut atlas = Atlas::new(8, 8);
    let sprite = solid(8, 8, Color::rgb(1, 0, 0));
    atlas.insert(&sprite).expect("first fits");
    let second = solid(8, 8, Color::rgb(2, 0, 0));
    atlas.insert(&second).expect("second fits after growth");
    assert_ne!(atlas.size(), (8, 8));
}

#[test]
fn atlas_insert_oversized_returns_none_without_panicking() {
    let mut atlas = Atlas::new(8, 8);
    let huge = solid(8192, 8192, Color::WHITE);
    assert_eq!(atlas.insert(&huge), None);
}

#[test]
fn atlas_contains_checks_bounds() {
    let atlas = Atlas::new(10, 10);
    assert!(atlas.contains(Rect::new(0, 0, 10, 10)));
    assert!(!atlas.contains(Rect::new(0, 0, 11, 10)));
    assert!(!atlas.contains(Rect::new(-1, 0, 5, 5)));
}

#[test]
fn choose_backend_matches_availability() {
    assert_eq!(choose_backend(BackendChoice::Auto, true), Backend::Gpu);
    assert_eq!(
        choose_backend(BackendChoice::Auto, false),
        Backend::Software
    );
}

#[test]
fn the_user_can_ask_for_a_backend() {
    assert_eq!(choose_backend(BackendChoice::Gpu, false), Backend::Gpu);
    assert_eq!(
        choose_backend(BackendChoice::Software, true),
        Backend::Software
    );
}

#[test]
fn a_backend_choice_picks_the_backends_it_allows() {
    assert_eq!(BackendChoice::Auto.backends(), wgpu::Backends::all());
    assert_eq!(BackendChoice::Vulkan.backends(), wgpu::Backends::VULKAN);
    assert_eq!(BackendChoice::Gl.backends(), wgpu::Backends::GL);
    assert!(BackendChoice::Software.backends().is_empty());
}

#[test]
fn a_new_atlas_has_never_been_uploaded() {
    let mut atlas = Atlas::new(64, 64);
    assert!(atlas.take_dirty(), "a new atlas has to be uploaded");
    assert!(!atlas.take_dirty(), "the flag is cleared when it is taken");
}

#[test]
fn a_new_sprite_makes_the_atlas_dirty() {
    let mut atlas = Atlas::new(64, 64);
    let sprite = solid(4, 4, Color::rgb(1, 2, 3));
    atlas.insert(&sprite).expect("the sprite fits");
    assert!(atlas.take_dirty(), "the new sprite changed the atlas");
}

#[test]
fn a_sprite_that_is_already_in_the_atlas_leaves_it_clean() {
    let mut atlas = Atlas::new(64, 64);
    let sprite = solid(4, 4, Color::rgb(1, 2, 3));
    atlas.insert(&sprite).expect("the sprite fits");
    assert!(atlas.take_dirty(), "the new sprite changed the atlas");
    atlas.insert(&sprite).expect("the sprite fits");
    assert!(!atlas.take_dirty(), "the same sprite changed nothing");
}

#[test]
fn a_grown_atlas_is_dirty() {
    let mut atlas = Atlas::new(8, 8);
    let sprite = solid(4, 4, Color::rgb(1, 2, 3));
    atlas.insert(&sprite).expect("the sprite fits");
    assert!(atlas.take_dirty(), "the new sprite changed the atlas");
    for shade in 0..8u8 {
        let other = solid(4, 4, Color::rgb(shade, shade, shade));
        atlas
            .insert(&other)
            .expect("the sprite fits after the growth");
    }
    assert_ne!(atlas.size(), (8, 8), "the atlas grew");
    assert!(atlas.take_dirty(), "a growth re-packs every entry");
}

#[test]
fn resolve_uvs_repairs_quads_after_atlas_growth() {
    // A tiny atlas forces growth while recording: quads recorded before
    // the growth carry stale UVs until resolve_uvs refreshes them.
    let mut atlas = Atlas::new(8, 8);
    let mut batch = QuadBatch::new();
    let sprites: Vec<Sprite> = (0..4u8).map(|i| solid(8, 8, Color::rgb(i, 0, 0))).collect();
    for sprite in &sprites {
        batch
            .record_sprite(sprite, Rect::new(0, 0, 8, 8), &mut atlas)
            .expect("sprite fits after growth");
    }
    assert_ne!(atlas.size(), (8, 8), "recording must have grown the atlas");
    batch.resolve_uvs(&atlas);
    for (quad, sprite) in batch.quads().iter().zip(&sprites) {
        let (sx, sy, sw, sh) = quad.uv.expect("textured quad");
        assert_eq!((sw, sh), (sprite.width, sprite.height));
        for row in 0..sprite.height {
            for col in 0..sprite.width {
                let index = (sy as usize + row as usize) * atlas.size().0 as usize
                    + sx as usize
                    + col as usize;
                assert_eq!(
                    atlas.pixels()[index],
                    sprite.pixels[row as usize * sprite.width as usize + col as usize],
                    "quad {quad:?} samples the wrong atlas region"
                );
            }
        }
    }
}
