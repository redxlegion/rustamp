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
mod error;
mod skin;

pub use archive::{Archive, MAX_ENTRIES, MAX_ENTRY_BYTES, MAX_TOTAL_BYTES};
pub use bitmap::{Bitmap, Pixel};
pub use error::SkinError;
pub use skin::SkinDefect;
