//! Classic (Winamp 2.x style) skins: a set of BMP sprites, window shape
//! masks (`*.bmpskn`), and the `pledit.txt` / `viscolor.txt` configuration.
//!
//! Loading is forgiving per asset: a malformed sprite is recorded as a
//! [`SkinDefect`] and skipped rather than failing the whole skin.

use std::collections::BTreeMap;
use std::path::Path;

use crate::fonts::{FontKind, SpriteFont, extract_font};
use crate::{Archive, Bitmap, Pedit, SkinDefect, SkinError, VisColor};

/// A classic skin assembled from a `.wsz` archive.
#[derive(Debug, Clone)]
pub struct ClassicSkin {
    sprites: BTreeMap<String, Bitmap>,
    masks: BTreeMap<String, Bitmap>,
    pedit: Pedit,
    viscolor: VisColor,
    defects: Vec<SkinDefect>,
}

impl ClassicSkin {
    /// Look up a sprite by name (case-insensitive, e.g. `"main.bmp"`).
    pub fn sprite(&self, name: &str) -> Option<&Bitmap> {
        self.sprites.get(&name.to_ascii_lowercase())
    }

    /// Cut a sub-rectangle out of the named sprite.
    pub fn cut(&self, name: &str, x: u32, y: u32, width: u32, height: u32) -> Option<Bitmap> {
        self.sprite(name)?.cut(x, y, width, height)
    }

    /// The sprite font for `kind`, cut from its BMP (`text.bmp`,
    /// `numbers.bmp`, or `nums_ex.bmp`). Returns `None` when the sprite is
    /// absent or too small for the full grid, or for `Gen`/`GenEx`, whose
    /// glyphs are variable-width upstream.
    pub fn font(&self, kind: FontKind) -> Option<SpriteFont> {
        let name = match kind {
            FontKind::Text => "text.bmp",
            FontKind::Numbers => "numbers.bmp",
            FontKind::NumbersEx => "nums_ex.bmp",
            FontKind::Gen | FontKind::GenEx => return None,
        };
        extract_font(self.sprite(name)?, kind)
    }

    /// Shape mask for a window (e.g. `"main"`), from its `*.bmpskn` file.
    pub fn mask(&self, window: &str) -> Option<&Bitmap> {
        self.masks.get(&window.to_ascii_lowercase())
    }

    /// The `pledit.txt` configuration (empty when the file is absent).
    pub fn pedit(&self) -> &Pedit {
        &self.pedit
    }

    /// The `viscolor.txt` colour table (empty when the file is absent).
    pub fn viscolor(&self) -> &VisColor {
        &self.viscolor
    }

    /// Non-fatal defects recorded while assembling this skin.
    pub fn defects(&self) -> &[SkinDefect] {
        &self.defects
    }

    /// Iterate the decoded sprites by (lowercase) file name.
    pub fn sprites(&self) -> impl Iterator<Item = (&str, &Bitmap)> {
        self.sprites
            .iter()
            .map(|(name, bitmap)| (name.as_str(), bitmap))
    }
}

/// Assemble a [`ClassicSkin`] from an opened archive.
///
/// Every `.bmp` entry becomes a sprite and every `.bmpskn` entry becomes a
/// window mask; decoding failures become defects and the entry is skipped.
/// `pledit.txt` and `viscolor.txt` are parsed when present.
pub fn assemble_classic(archive: &Archive) -> Result<ClassicSkin, SkinError> {
    let mut sprites = BTreeMap::new();
    let mut masks = BTreeMap::new();
    let mut defects = Vec::new();
    for name in archive.names() {
        let Some(bytes) = archive.get(name) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if let Some(stem) = lower.strip_suffix(".bmpskn") {
            match Bitmap::decode_bmp(bytes) {
                Ok(bitmap) => {
                    masks.insert(stem.to_string(), bitmap);
                }
                Err(error) => defects.push(SkinDefect::new(name, error.to_string())),
            }
        } else if Path::new(&lower)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("bmp"))
        {
            match Bitmap::decode_bmp(bytes) {
                Ok(bitmap) => {
                    sprites.insert(lower, bitmap);
                }
                Err(error) => defects.push(SkinDefect::new(name, error.to_string())),
            }
        }
        // Other entries (pledit.txt, viscolor.txt, ...) are handled below.
    }
    let pedit = archive
        .get("pledit.txt")
        .map(|bytes| Pedit::parse(&String::from_utf8_lossy(bytes)))
        .unwrap_or_default();
    let viscolor = archive
        .get("viscolor.txt")
        .map(|bytes| VisColor::parse(&String::from_utf8_lossy(bytes)))
        .unwrap_or_default();
    if sprites.is_empty() {
        return Err(SkinError::Unsupported(
            "classic skin has no usable sprite assets".to_owned(),
        ));
    }
    Ok(ClassicSkin {
        sprites,
        masks,
        pedit,
        viscolor,
        defects,
    })
}
