//! Skin models and defects.
//!
//! Loading is forgiving per asset: a malformed sprite is recorded as a
//! [`SkinDefect`] and skipped rather than failing the whole skin. A skin
//! with no usable assets at all is a hard error.

use crate::{Archive, ClassicSkin, SkinError, assemble_classic};

/// A loaded skin: a classic sprite skin, or (in a later task) a modern
/// WasabiXML skin.
#[derive(Debug, Clone)]
pub enum Skin {
    /// A classic skin: BMP sprites, masks, `pledit.txt`, `viscolor.txt`.
    Classic(ClassicSkin),
}

impl Skin {
    /// Whether this skin is a classic (sprite-based) skin.
    pub fn is_classic(&self) -> bool {
        matches!(self, Self::Classic(_))
    }

    /// Non-fatal defects recorded while loading this skin.
    pub fn defects(&self) -> &[SkinDefect] {
        match self {
            Self::Classic(classic) => classic.defects(),
        }
    }
}

/// Load a skin from raw archive bytes.
///
/// Classic skins (no `skin.xml`) are assembled with [`assemble_classic`].
/// Modern skins are not supported yet and return an error.
pub fn load(bytes: &[u8]) -> Result<Skin, SkinError> {
    let archive = Archive::open(bytes)?;
    if archive.get("skin.xml").is_some() {
        return Err(SkinError::Unsupported(
            "modern (WasabiXML) skins are not supported yet".to_string(),
        ));
    }
    Ok(Skin::Classic(assemble_classic(&archive)?))
}

/// A non-fatal defect found while loading a skin: a malformed sprite, an
/// unsupported feature, a missing optional asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinDefect {
    /// Asset or feature the defect concerns, e.g. `"main.bmp"`.
    pub path: String,
    /// Human-readable description.
    pub message: String,
}

impl SkinDefect {
    /// Create a defect for `path` with a description.
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}
