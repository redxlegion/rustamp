//! Winamp skin loading: `.wsz`/`.wal`/`.zip` archives, BMP sprites, and the
//! classic and modern skin models.
//!
//! A skin file is a ZIP archive. `.wsz` and `.wal` are ZIPs with no special
//! format, so a single archive reader serves all three extensions. Archives
//! are hostile input: entry count, per-entry size and total uncompressed size
//! are capped, path-traversal entries are dropped, and no entry is ever
//! extracted to disk.

#![forbid(unsafe_code)]

mod archive;
mod bitmap;
mod classic;
mod error;
mod fonts;
mod layout;
mod modern;
mod pedit;
mod skin;
mod viscolor;

pub use archive::{Archive, MAX_ENTRIES, MAX_ENTRY_BYTES, MAX_TOTAL_BYTES};
pub use bitmap::{Bitmap, MAX_SKIN_PIXELS, Pixel};
pub use classic::{ClassicSkin, assemble_classic, assemble_classic_bounded};
pub use error::SkinError;
pub use fonts::{FontKind, SpriteFont, glyph_grid};
pub use layout::{
    MAIN_WINDOW_HEIGHT, MAIN_WINDOW_SIZE, MAIN_WINDOW_WIDTH, TITLEBAR_HEIGHT, mask_shape,
    transparency_key_pixels,
};
pub use modern::{ModernSkin, assemble_modern, assemble_modern_bounded};
pub use pedit::Pedit;
pub use skin::{MAX_ARCHIVE_BYTES, Skin, SkinDefect, embedded_default, load, load_file};
pub use viscolor::VisColor;
