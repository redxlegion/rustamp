//! Skin models and defects.
//!
//! Loading is forgiving per asset: a malformed sprite is recorded as a
//! [`SkinDefect`] and skipped rather than failing the whole skin. A skin
//! with no usable assets at all is a hard error.

use std::path::Path;

use crate::{Archive, ClassicSkin, ModernSkin, SkinError, assemble_classic, assemble_modern};

/// A loaded skin: a classic sprite skin or a modern (WasabiXML) skin.
#[derive(Debug, Clone)]
// The classic and modern payloads differ in size; boxing would add friction
// at every match site for no benefit.
#[allow(clippy::large_enum_variant)]
pub enum Skin {
    /// A classic skin: BMP sprites, masks, `pledit.txt`, `viscolor.txt`.
    Classic(ClassicSkin),
    /// A modern skin, assembled as a static subset.
    Modern(ModernSkin),
}

impl Skin {
    /// Whether this skin is a classic (sprite-based) skin.
    pub fn is_classic(&self) -> bool {
        matches!(self, Self::Classic(_))
    }

    /// Whether this skin is a modern (WasabiXML) skin.
    pub fn is_modern(&self) -> bool {
        matches!(self, Self::Modern(_))
    }

    /// Non-fatal defects recorded while loading this skin.
    pub fn defects(&self) -> &[SkinDefect] {
        match self {
            Self::Classic(classic) => classic.defects(),
            Self::Modern(modern) => modern.defects(),
        }
    }
}

/// Load a skin from raw archive bytes.
///
/// A skin is modern when the archive contains a `skin.xml`; otherwise it is
/// assembled as a classic sprite skin with [`assemble_classic`]. Modern
/// skins are assembled as a static subset: only the first window's
/// `<Background>` and static `<Image>` elements are used; scripts are
/// detected and ignored.
pub fn load(bytes: &[u8]) -> Result<Skin, SkinError> {
    let archive = Archive::open(bytes)?;
    if archive.get("skin.xml").is_some() {
        Ok(Skin::Modern(assemble_modern(&archive)?))
    } else {
        Ok(Skin::Classic(assemble_classic(&archive)?))
    }
}

/// Load a skin from a file on disk.
pub fn load_file(path: &Path) -> Result<Skin, SkinError> {
    let bytes = std::fs::read(path).map_err(|error| SkinError::Io(error.to_string()))?;
    load(&bytes)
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
