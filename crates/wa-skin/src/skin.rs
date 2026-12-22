//! Skin models and defects.
//!
//! Loading is forgiving per asset: a malformed sprite is recorded as a
//! [`SkinDefect`] and skipped rather than failing the whole skin. A skin
//! with no usable assets at all is a hard error.

/// A non-fatal defect found while loading a skin: a malformed sprite, an
/// unsupported feature, a missing optional asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinDefect {
    /// Asset or feature the defect concerns, e.g. `"main.bmp"`.
    pub asset: String,
    /// Human-readable description.
    pub message: String,
}

impl SkinDefect {
    /// Create a defect for `asset` with a description.
    pub fn new(asset: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            asset: asset.into(),
            message: message.into(),
        }
    }
}
