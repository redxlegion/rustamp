//! The title bar's buttons, shared by the windows that carry them.
//!
//! The main window, the playlist editor, the equalizer and the visualisation
//! window all end their title bar with the same three buttons, in the same
//! places, and they draw the classic's own art.

use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect};
use crate::model::HitTarget;
use crate::widgets::draw_centred_text;

/// The places of the title bar's minimize, shade and close buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleButtons {
    /// The minimize button.
    pub minimize: Rect,
    /// The shade button.
    pub shade: Rect,
    /// The close button.
    pub close: Rect,
}

/// The buttons' places, the same as the main window's.
#[must_use]
pub fn title_buttons() -> TitleButtons {
    TitleButtons {
        minimize: Rect::new(244, 3, 9, 9),
        shade: Rect::new(254, 3, 9, 9),
        close: Rect::new(264, 3, 9, 9),
    }
}

/// Draws the minimize, shade and close buttons.
///
/// A skin without the classic's button art gets the palette's buttons.
pub fn draw_title_buttons(
    canvas: &mut impl Canvas,
    skin: &ActiveSkin,
    buttons: &TitleButtons,
    shaded: bool,
    pressed: Option<HitTarget>,
) {
    let Some(art) = skin.title_bar_art() else {
        canvas.fill_rect(buttons.minimize, skin.palette.button);
        draw_centred_text(canvas, buttons.minimize, "_", skin.palette.button_text);
        draw_centred_text(canvas, buttons.shade, "^", skin.palette.button_text);
        draw_centred_text(canvas, buttons.close, "X", skin.palette.button_text);
        return;
    };

    let minimize = if pressed == Some(HitTarget::MinimizeButton) {
        &art.minimize_pressed
    } else {
        &art.minimize
    };
    let (shade, shade_pressed) = if shaded {
        (&art.shade_shaded, &art.shade_shaded_pressed)
    } else {
        (&art.shade, &art.shade_pressed)
    };
    let close = if pressed == Some(HitTarget::CloseButton) {
        &art.close_pressed
    } else {
        &art.close
    };

    canvas.blit(minimize, buttons.minimize);
    canvas.blit(
        if pressed == Some(HitTarget::ShadeButton) {
            shade_pressed
        } else {
            shade
        },
        buttons.shade,
    );
    canvas.blit(close, buttons.close);
}

/// Returns the button at `(x, y)`, if there is one.
#[must_use]
pub fn title_button_at(buttons: &TitleButtons, x: i32, y: i32) -> Option<HitTarget> {
    if buttons.minimize.contains(x, y) {
        return Some(HitTarget::MinimizeButton);
    }
    if buttons.shade.contains(x, y) {
        return Some(HitTarget::ShadeButton);
    }
    if buttons.close.contains(x, y) {
        return Some(HitTarget::CloseButton);
    }
    None
}
