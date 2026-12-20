//! PNG snapshots of a rendered canvas.

use crate::error::UiError;
use crate::software::SoftwareCanvas;

/// Encodes a canvas as an RGBA8 PNG image.
///
/// # Errors
///
/// Returns an error when the PNG encoder rejects the framebuffer, for example when the
/// canvas has no pixels.
pub fn encode_png(canvas: &SoftwareCanvas) -> Result<Vec<u8>, UiError> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, canvas.width(), canvas.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);

        let mut writer = encoder
            .write_header()
            .map_err(|err| UiError::Encode(err.to_string()))?;
        writer
            .write_image_data(canvas.pixels())
            .map_err(|err| UiError::Encode(err.to_string()))?;
    }

    Ok(bytes)
}
