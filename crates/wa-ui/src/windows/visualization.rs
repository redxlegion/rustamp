//! The visualisation window: the spectrum analyser's output, drawn as bars.

use super::draw_backdrop;
use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Color, Rect};
use crate::model::{HitTarget, UiAction, UiModel};
use crate::scale::ScaledCanvas;
use crate::skin::Skin;
use crate::strings::{StringId, current};
use crate::widgets::draw_centred_text;
use wa_plugin_host::VisBuffer;

/// Size of the visualisation window in logical pixels.
pub const VIS_WINDOW_SIZE: (u32, u32) = (275, 116);

/// Geometry of every part of the visualisation window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualizationLayout {
    /// Title bar.
    pub title_bar: Rect,
    /// The title bar's minimize, shade and close buttons.
    pub buttons: crate::windows::chrome::TitleButtons,
    /// Area the spectrum bars are drawn in.
    pub area: Rect,
}

/// Returns the geometry of the visualisation window.
#[must_use]
pub fn visualization_layout(skin: &Skin) -> VisualizationLayout {
    let title_bar = Rect::new(0, 0, 275, skin.title_bar_height);
    let top = title_bar.bottom() + 4;
    let bottom = i32::try_from(VIS_WINDOW_SIZE.1).unwrap_or(116) - 10;
    let area = Rect::new(8, top, 275 - 16, (bottom - top).max(0));

    VisualizationLayout {
        title_bar,
        buttons: crate::windows::chrome::title_buttons(),
        area,
    }
}

/// Renders the visualisation window into `canvas`, which must be [`VIS_WINDOW_SIZE`] times
/// `scale`. When `vis` is `Some`, the plugin's buffer is drawn into the
/// analyser area instead of the built-in bars.
pub fn render_visualization(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
    vis: Option<&VisBuffer>,
    shaded: bool,
) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_visualization(canvas, model, skin, vis, shaded);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_visualization(&mut scaled, model, skin, vis, shaded);
}

/// Draws the window at logical scale.
fn draw_visualization(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    vis: Option<&VisBuffer>,
    shaded: bool,
) {
    let layout = visualization_layout(skin.palette);
    canvas.clear(skin.palette.background);
    draw_backdrop(canvas, skin);

    canvas.fill_rect(layout.title_bar, skin.palette.title_bar);
    draw_centred_text(
        canvas,
        layout.title_bar,
        current(StringId::VisualizationTitle),
        skin.palette.title_text,
    );

    crate::windows::chrome::draw_title_buttons(canvas, skin, &layout.buttons, shaded, None);

    canvas.fill_rect(layout.area, skin.palette.panel);
    match vis {
        Some(buffer) => draw_plugin_buffer(canvas, layout.area, buffer),
        None => draw_visualization_bars(canvas, layout.area, &model.bands, skin),
    }

    let footer = Rect::new(
        0,
        layout.area.bottom(),
        275,
        i32::try_from(VIS_WINDOW_SIZE.1).unwrap_or(116) - layout.area.bottom(),
    );
    if !footer.is_empty() {
        draw_centred_text(
            canvas,
            footer,
            current(StringId::VisualizationFrequencyRange),
            skin.palette.dim_text,
        );
    }

    if let Some(shape) = skin.mask("mb") {
        canvas.apply_shape(&shape);
    }
}

/// Returns the part of the visualisation window at `(x, y)`, in logical pixels.
#[must_use]
pub fn visualization_hit_test(x: i32, y: i32, skin: &Skin) -> Option<HitTarget> {
    let layout = visualization_layout(skin);

    if let Some(button) = crate::windows::chrome::title_button_at(&layout.buttons, x, y) {
        return Some(button);
    }
    if layout.title_bar.contains(x, y) {
        return Some(HitTarget::TitleBar);
    }
    if layout.area.contains(x, y) {
        return Some(HitTarget::Visualizer);
    }

    None
}

/// Returns the action a click on `target` produces.
///
/// The visualisation is display-only; no target produces an action.
#[must_use]
pub fn visualization_action(
    _target: HitTarget,
    _x: i32,
    _y: i32,
    _skin: &Skin,
) -> Option<UiAction> {
    None
}

/// Draws a vis plugin's buffer into `rect`, nearest-neighbour scaled.
fn draw_plugin_buffer(canvas: &mut impl Canvas, rect: Rect, buffer: &VisBuffer) {
    if rect.is_empty() || buffer.width == 0 || buffer.height == 0 || buffer.pixels.is_empty() {
        return;
    }
    let dest_width = usize::try_from(rect.width).unwrap_or(0);
    let dest_height = usize::try_from(rect.height).unwrap_or(0);
    for dy in 0..dest_height {
        let source_y = dy * buffer.height as usize / dest_height;
        for dx in 0..dest_width {
            let source_x = dx * buffer.width as usize / dest_width;
            let Some(packed) = buffer
                .pixels
                .get(source_y * buffer.width as usize + source_x)
            else {
                continue;
            };
            canvas.blend_rect(
                Rect::new(
                    rect.x + i32::try_from(dx).unwrap_or(0),
                    rect.y + i32::try_from(dy).unwrap_or(0),
                    1,
                    1,
                ),
                Color {
                    r: u8::try_from(packed & 0xFF).unwrap_or(0),
                    g: u8::try_from((packed >> 8) & 0xFF).unwrap_or(0),
                    b: u8::try_from((packed >> 16) & 0xFF).unwrap_or(0),
                    a: u8::try_from((packed >> 24) & 0xFF).unwrap_or(0),
                },
            );
        }
    }
}

/// Draws the spectrum bars, from a classic skin's `viscolor.txt` when
/// available, falling back to the palette bar colour.
fn draw_visualization_bars(canvas: &mut impl Canvas, rect: Rect, bands: &[f32], skin: &ActiveSkin) {
    if let Some(classic) = skin.classic() {
        let colors: Vec<crate::canvas::Color> = classic
            .viscolor()
            .colors
            .iter()
            .map(|pixel| crate::active::color_from_pixel(*pixel))
            .collect();
        if !colors.is_empty() {
            // The classic groups the bands in fours and draws one bar per group.
            let bars = crate::widgets::grouped_bands(bands);
            crate::widgets::draw_visualizer_bands_colors(canvas, rect, &bars, &colors);
            return;
        }
    }
    // The classic groups the bands in fours and draws one bar per group.
    let bars = crate::widgets::grouped_bands(bands);
    crate::widgets::draw_visualizer_bands(canvas, rect, &bars, skin.palette);
}
