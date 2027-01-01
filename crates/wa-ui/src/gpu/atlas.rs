//! Content-addressed sprite atlas.
//!
//! Sprites are packed row-wise (shelf packing) into a single pixel buffer.
//! Inserting a sprite whose pixels already exist returns the existing
//! rect; distinct sprites never overlap. When the atlas fills, it doubles
//! in each dimension (up to 4096×4096) and re-packs every entry in
//! insertion order. Inserting a sprite that cannot fit even at the maximum
//! size returns `None` instead of panicking.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::canvas::{Color, Rect, Sprite};

/// Maximum atlas width and height in pixels.
pub const MAX_ATLAS_SIZE: u32 = 4096;

/// A packed sprite atlas.
#[derive(Debug)]
pub struct Atlas {
    width: u32,
    height: u32,
    pixels: Vec<Color>,
    /// `(content hash, rect, sprite)` in insertion order.
    entries: Vec<(u64, Rect, Sprite)>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    /// Whether the contents changed since the last [`Atlas::take_dirty`].
    dirty: bool,
}

impl Atlas {
    /// Creates an empty atlas of `width` × `height` pixels, clamped to
    /// 1..=4096 in each dimension.
    pub fn new(width: u32, height: u32) -> Self {
        let width = width.clamp(1, MAX_ATLAS_SIZE);
        let height = height.clamp(1, MAX_ATLAS_SIZE);
        Self {
            width,
            height,
            pixels: vec![
                Color::rgba(0, 0, 0, 0);
                usize::try_from(width).unwrap_or(1) * usize::try_from(height).unwrap_or(1)
            ],
            entries: Vec::new(),
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            dirty: true,
        }
    }

    /// The atlas dimensions in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The packed pixel buffer, row-major, `width * height` entries.
    pub fn pixels(&self) -> &[Color] {
        &self.pixels
    }

    /// Whether the atlas contents changed since the last call, and clears
    /// the flag.
    ///
    /// The flag is set when a sprite is placed into the atlas, and when
    /// the atlas grows: a growth re-packs every entry, so every pixel
    /// moves. A sprite that is already in the atlas leaves it untouched
    /// and does not set the flag.
    ///
    /// A new atlas counts as changed: its contents have never been
    /// uploaded.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.dirty, false)
    }

    /// Whether `rect` lies fully inside the atlas bounds.
    pub fn contains(&self, rect: Rect) -> bool {
        rect.x >= 0
            && rect.y >= 0
            && rect.width >= 0
            && rect.height >= 0
            && i64::from(rect.x) + i64::from(rect.width) <= i64::from(self.width)
            && i64::from(rect.y) + i64::from(rect.height) <= i64::from(self.height)
    }

    /// Inserts `source`, returning its atlas rect. Identical sprites return
    /// the same rect. Returns `None` when the sprite cannot fit even at the
    /// maximum atlas size.
    pub fn insert(&mut self, source: &Sprite) -> Option<Rect> {
        if source.width == 0 || source.height == 0 {
            return None;
        }
        let hash = hash_sprite(source);
        if let Some((_, rect, _)) = self
            .entries
            .iter()
            .find(|(entry_hash, _, _)| *entry_hash == hash)
        {
            return Some(*rect);
        }
        loop {
            if let Some(rect) = self.place(source, hash) {
                self.write_pixels(source, rect);
                return Some(rect);
            }
            if self.width >= MAX_ATLAS_SIZE && self.height >= MAX_ATLAS_SIZE {
                return None;
            }
            self.grow();
        }
    }

    /// Attempts shelf placement for `source`; `None` when it does not fit
    /// in the remaining rows.
    fn place(&mut self, source: &Sprite, hash: u64) -> Option<Rect> {
        let (w, h) = (source.width, source.height);
        if w > self.width || h > self.height {
            return None;
        }
        if self.cursor_x + w > self.width {
            self.cursor_x = 0;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }
        if self.cursor_y + h > self.height {
            return None;
        }
        let rect = Rect::new(
            i32::try_from(self.cursor_x).unwrap_or(0),
            i32::try_from(self.cursor_y).unwrap_or(0),
            i32::try_from(w).unwrap_or(0),
            i32::try_from(h).unwrap_or(0),
        );
        self.cursor_x += w;
        self.row_height = self.row_height.max(h);
        self.entries.push((hash, rect, source.clone()));
        // A new sprite changed the atlas contents.
        self.dirty = true;
        Some(rect)
    }

    /// Copies `source`'s pixels into the atlas buffer at `rect`. A sprite
    /// whose pixel buffer is shorter than `width * height` is skipped rather
    /// than panicking.
    fn write_pixels(&mut self, source: &Sprite, rect: Rect) {
        if source.pixels.len() < source.width as usize * source.height as usize {
            return;
        }
        let width = usize::try_from(self.width).unwrap_or(0);
        let x0 = usize::try_from(rect.x).unwrap_or(0);
        let y0 = usize::try_from(rect.y).unwrap_or(0);
        for row in 0..source.height {
            let src = row * source.width;
            let dst = (y0 + usize::try_from(row).unwrap_or(0)) * width + x0;
            if dst + source.width as usize > self.pixels.len() {
                return;
            }
            self.pixels[dst..dst + source.width as usize].copy_from_slice(
                &source.pixels[src as usize..src as usize + source.width as usize],
            );
        }
    }

    /// Doubles the atlas in each dimension (capped at 4096) and re-packs
    /// every entry in insertion order.
    fn grow(&mut self) {
        let width = (self.width * 2).min(MAX_ATLAS_SIZE);
        let height = (self.height * 2).min(MAX_ATLAS_SIZE);
        if width == self.width && height == self.height {
            return;
        }
        let sprites: Vec<Sprite> = self
            .entries
            .iter()
            .map(|(_, _, sprite)| sprite.clone())
            .collect();
        self.width = width;
        self.height = height;
        self.pixels = vec![
            Color::rgba(0, 0, 0, 0);
            usize::try_from(width).unwrap_or(1)
                * usize::try_from(height).unwrap_or(1)
        ];
        self.entries.clear();
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.row_height = 0;
        // The growth re-packed every entry: every pixel moved.
        self.dirty = true;
        for sprite in &sprites {
            if let Some(rect) = self.place(sprite, hash_sprite(sprite)) {
                self.write_pixels(sprite, rect);
            }
        }
    }

    /// The atlas rect of the entry with content hash `hash`, if present.
    /// Used to re-resolve recorded quads after an atlas growth re-packs
    /// every entry.
    pub fn rect_for_hash(&self, hash: u64) -> Option<Rect> {
        self.entries
            .iter()
            .find(|(entry_hash, _, _)| *entry_hash == hash)
            .map(|(_, rect, _)| *rect)
    }
}

/// Content hash of a sprite: dimensions plus every pixel channel.
pub(crate) fn hash_sprite(sprite: &Sprite) -> u64 {
    let mut hasher = DefaultHasher::new();
    sprite.width.hash(&mut hasher);
    sprite.height.hash(&mut hasher);
    for pixel in &sprite.pixels {
        pixel.r.hash(&mut hasher);
        pixel.g.hash(&mut hasher);
        pixel.b.hash(&mut hasher);
        pixel.a.hash(&mut hasher);
    }
    hasher.finish()
}
