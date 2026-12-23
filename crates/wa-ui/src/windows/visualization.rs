//! The visualisation window: the spectrum analyser's output, drawn as bars.

use super::draw_backdrop;
use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect};
use crate::model::{HitTarget, UiAction, UiModel};
use crate::scale::ScaledCanvas;
use crate::skin::Skin;
use crate::widgets::draw_centred_text;

/// Size of the visualisation window in logical pixels.
pub const VIS_WINDOW_SIZE: (u32, u32) = (275, 116);

/// Geometry of every part of the visualisation window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualizationLayout {
    /// Title bar.
    pub title_bar: Rect,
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

    VisualizationLayout { title_bar, area }
}

/// Renders the visualisation window into `canvas`, which must be [`VIS_WINDOW_SIZE`] times
/// `scale`.
pub fn render_visualization(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_visualization(canvas, model, skin);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_visualization(&mut scaled, model, skin);
}

/// Draws the window at logical scale.
fn draw_visualization(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin) {
    let layout = visualization_layout(skin.palette);
    canvas.clear(skin.palette.background);
    draw_backdrop(canvas, skin);

    canvas.fill_rect(layout.title_bar, skin.palette.title_bar);
    draw_centred_text(
        canvas,
        layout.title_bar,
        "SPECTRUM",
        skin.palette.title_text,
    );

    canvas.fill_rect(layout.area, skin.palette.panel);
    draw_visualization_bars(canvas, layout.area, &model.bands, skin);

    let footer = Rect::new(
        0,
        layout.area.bottom(),
        275,
        i32::try_from(VIS_WINDOW_SIZE.1).unwrap_or(116) - layout.area.bottom(),
    );
    if !footer.is_empty() {
        draw_centred_text(canvas, footer, "40 Hz - 16 kHz", skin.palette.dim_text);
    }

    if let Some(shape) = skin.mask("mb") {
        canvas.apply_shape(&shape);
    }
}

/// Returns the part of the visualisation window at `(x, y)`, in logical pixels.
#[must_use]
pub fn visualization_hit_test(x: i32, y: i32, skin: &Skin) -> Option<HitTarget> {
    let layout = visualization_layout(skin);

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
            crate::widgets::draw_visualizer_bands_colors(canvas, rect, bands, &colors);
            return;
        }
    }
    crate::widgets::draw_visualizer_bands(canvas, rect, bands, skin.palette);
}
