//! PNG snapshots of a rendered canvas.

use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect, Sprite};
use crate::error::UiError;
use crate::host::docked_layout;
use crate::model::{UiModel, WindowKind};
use crate::software::SoftwareCanvas;
use crate::windows::{render_equalizer, render_main, render_playlist, render_visualization};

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

/// Renders all four classic windows stacked vertically and encodes them as one PNG.
///
/// The windows are drawn at `scale` and placed at the docked layout, so the image is
/// exactly `275 * scale` pixels wide.
///
/// # Errors
///
/// Returns an error when the PNG encoder rejects the framebuffer.
pub fn render_snapshot(model: &UiModel, skin: &ActiveSkin, scale: u32) -> Result<Vec<u8>, UiError> {
    let scale = scale.max(1);
    let layout = docked_layout((0, 0), scale, crate::windows::MAIN_WINDOW_SIZE.1);
    let mut canvas = SoftwareCanvas::new(
        u32::try_from(layout.vis.width).unwrap_or(0),
        u32::try_from(layout.vis.bottom()).unwrap_or(0),
    );

    let windows = [
        (WindowKind::Main, layout.main),
        (WindowKind::Equalizer, layout.eq),
        (WindowKind::Playlist, layout.playlist),
        (WindowKind::Visualization, layout.vis),
    ];

    for (kind, rect) in windows {
        let mut window_canvas = SoftwareCanvas::new(
            u32::try_from(rect.width).unwrap_or(0),
            u32::try_from(rect.height).unwrap_or(0),
        );
        match kind {
            WindowKind::Main => {
                render_main(&mut window_canvas, model, skin, scale, true, false, None);
            }
            WindowKind::Equalizer => {
                render_equalizer(&mut window_canvas, model, skin, scale, false);
            }
            WindowKind::Playlist => render_playlist(&mut window_canvas, model, skin, scale, false),
            WindowKind::Visualization => {
                render_visualization(&mut window_canvas, model, skin, scale, None, false);
            }
        }

        let sprite = Sprite::from_fn(
            u32::try_from(rect.width).unwrap_or(0),
            u32::try_from(rect.height).unwrap_or(0),
            |x, y| window_canvas.pixel(x, y).unwrap_or_default(),
        );
        canvas.blit(&sprite, Rect::new(0, rect.y, rect.width, rect.height));
    }

    encode_png(&canvas)
}
