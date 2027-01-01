//! The playlist editor's bottom buttons.
//!
//! The classic draws five buttons over the bottom left of the playlist
//! window: add, remove, select and misc, plus the list button at the right.
//! Every one opens a menu.

use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect};

pub use crate::model::PlaylistButton;

/// The height of the classic's playlist window.
const WINDOW_HEIGHT: i32 = 232;

/// The buttons' places, as the classic draws them.
#[must_use]
pub fn playlist_buttons() -> [(PlaylistButton, Rect); 5] {
    let top = WINDOW_HEIGHT - 66;
    [
        (PlaylistButton::Add, Rect::new(14, top, 22, 18)),
        (PlaylistButton::Remove, Rect::new(43, top, 22, 18)),
        (PlaylistButton::Select, Rect::new(72, top, 22, 18)),
        (PlaylistButton::Misc, Rect::new(101, top, 22, 18)),
        (PlaylistButton::List, Rect::new(231, top, 22, 18)),
    ]
}

/// The button at `(x, y)`, if there is one.
#[must_use]
pub fn playlist_button_at(x: i32, y: i32) -> Option<PlaylistButton> {
    playlist_buttons()
        .into_iter()
        .find(|(_, rect)| rect.contains(x, y))
        .map(|(button, _)| button)
}

/// The classic's art of the five buttons.
///
/// The buttons are in `pledit.bmp`, in one row at the bottom, with the
/// pressed button's art beside the button's own.
#[derive(Debug)]
pub struct PlaylistButtonArt {
    /// The button's art, in the order of [`playlist_buttons`].
    pub normal: [crate::canvas::Sprite; 5],
    /// The button's art while it is pressed.
    pub pressed: [crate::canvas::Sprite; 5],
}

/// Cuts the buttons' art out of `pledit.bmp`.
#[must_use]
pub fn playlist_button_art(skin: &ActiveSkin) -> Option<PlaylistButtonArt> {
    let mut normal = Vec::new();
    let mut pressed = Vec::new();
    // The buttons sit in `pledit.bmp` 50 pixels apart, with the pressed art
    // 23 pixels to the right of the button's own. The classic keeps three
    // rows of them: the pressed one at the top, the one under the pointer
    // in the middle and the plain one at the bottom.
    for column in [0_u32, 54, 104, 154, 204] {
        normal.push(skin.cut("pledit.bmp", column, 149, 22, 18)?);
        pressed.push(skin.cut("pledit.bmp", column + 23, 111, 22, 18)?);
    }
    Some(PlaylistButtonArt {
        normal: normal.try_into().ok()?,
        pressed: pressed.try_into().ok()?,
    })
}

/// Draws the playlist's buttons.
pub fn draw_playlist_buttons(
    canvas: &mut impl Canvas,
    skin: &ActiveSkin,
    pressed: Option<PlaylistButton>,
) {
    let art = playlist_button_art(skin);
    for (index, (button, rect)) in playlist_buttons().into_iter().enumerate() {
        if let Some(art) = &art {
            let sprite = if pressed == Some(button) {
                &art.pressed[index]
            } else {
                &art.normal[index]
            };
            canvas.blit(sprite, rect);
        } else {
            // A skin without the classic's art gets the palette's button with
            // the command's name on it.
            canvas.fill_rect(rect, skin.palette.button);
            crate::widgets::draw_centred_text(
                canvas,
                rect,
                button.label(),
                skin.palette.button_text,
            );
        }
    }
}
