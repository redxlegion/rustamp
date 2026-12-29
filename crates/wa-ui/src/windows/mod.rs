//! The classic windows.

use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect};

/// Draws the modern skin's background image (scaled to the surface) first,
/// before classic widgets draw on top. Returns `true` when a backdrop was
/// drawn; without a modern background the surface is left untouched.
pub fn draw_backdrop(canvas: &mut impl Canvas, skin: &ActiveSkin) -> bool {
    let (width, height) = canvas.size();
    let Some(sprite) = skin.modern_background_sprite((width, height)) else {
        return false;
    };
    let width = i32::try_from(sprite.width).unwrap_or(i32::MAX);
    let height = i32::try_from(sprite.height).unwrap_or(i32::MAX);
    canvas.blit(&sprite, Rect::new(0, 0, width, height));
    true
}

pub mod chrome;
pub mod equalizer;
pub mod main;
pub mod playlist;
pub mod playlist_buttons;
pub mod visualization;

pub use chrome::{TitleButtons, draw_title_buttons, title_button_at, title_buttons};
pub use equalizer::{
    EQ_WINDOW_SIZE, EqualizerLayout, equalizer_action, equalizer_hit_test, equalizer_layout,
    render_equalizer,
};
pub use main::{
    MAIN_WINDOW_SIZE, MainLayout, SHADE_WINDOW_SIZE, ShadeLayout, main_action, main_hit_test,
    main_layout, main_shade_action, main_shade_hit_test, render_main, render_main_shaded,
    shade_layout,
};
pub use playlist::{
    PLAYLIST_ROW_HEIGHT, PLAYLIST_WINDOW_SIZE, PlaylistLayout, playlist_action, playlist_hit_test,
    playlist_layout, render_playlist,
};
pub use visualization::{
    VIS_WINDOW_SIZE, VisualizationLayout, render_visualization, visualization_action,
    visualization_hit_test, visualization_layout,
};
