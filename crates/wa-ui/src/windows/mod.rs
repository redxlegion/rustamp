//! The classic windows.

pub mod equalizer;
pub mod main;
pub mod playlist;
pub mod visualization;

pub use equalizer::{
    EQ_WINDOW_SIZE, EqualizerLayout, equalizer_action, equalizer_hit_test, equalizer_layout,
    render_equalizer,
};
pub use main::{
    MAIN_WINDOW_SIZE, MainLayout, main_action, main_hit_test, main_layout, render_main,
};
pub use playlist::{
    PLAYLIST_ROW_HEIGHT, PLAYLIST_WINDOW_SIZE, PlaylistLayout, playlist_action, playlist_hit_test,
    playlist_layout, render_playlist,
};
pub use visualization::{
    VIS_WINDOW_SIZE, VisualizationLayout, render_visualization, visualization_action,
    visualization_hit_test, visualization_layout,
};
