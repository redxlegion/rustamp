//! Pure layout logic for the winit host: docking, snapping and shading.
//!
//! No window is created; these tests exercise the geometry decisions the host makes.

use wa_ui::{Rect, WindowKind, docked_layout, shade_height, snap_position};

#[test]
fn docked_windows_stack_vertically_without_gaps() {
    let layout = docked_layout((10, 20), 1);

    assert_eq!(layout.main.x, 10);
    assert_eq!(layout.eq.x, 10);
    assert_eq!(layout.playlist.x, 10);
    assert_eq!(layout.vis.x, 10);

    assert_eq!(layout.eq.y, layout.main.bottom());
    assert_eq!(layout.playlist.y, layout.eq.bottom());
    assert_eq!(layout.vis.y, layout.playlist.bottom());

    assert_eq!(layout.main, Rect::new(10, 20, 275, 116));
    assert_eq!(layout.eq, Rect::new(10, 136, 275, 116));
    assert_eq!(layout.playlist, Rect::new(10, 252, 275, 232));
    assert_eq!(layout.vis, Rect::new(10, 484, 275, 116));
}

#[test]
fn scaling_keeps_the_layout_proportional() {
    let plain = docked_layout((10, 20), 1);
    let doubled = docked_layout((10, 20), 2);

    assert_eq!(doubled.main, Rect::new(10, 20, 550, 232));
    assert_eq!(doubled.eq.y, 20 + 232);
    assert_eq!(doubled.playlist.y, 20 + 464);
    assert_eq!(doubled.vis.y, 20 + 928);
    assert_eq!(doubled.vis.height, 232);

    assert_eq!(doubled.main.width, plain.main.width * 2);
    assert_eq!(doubled.playlist.height, plain.playlist.height * 2);
}

#[test]
fn snapping_pulls_windows_within_the_threshold() {
    let other = Rect::new(0, 0, 100, 50);

    // Six pixels from the other's right edge: snap flush.
    assert_eq!(
        snap_position(Rect::new(106, 0, 50, 50), &[other], 10),
        (100, 0)
    );

    // Twenty pixels away: outside the threshold, untouched.
    assert_eq!(
        snap_position(Rect::new(120, 0, 50, 50), &[other], 10),
        (120, 0)
    );

    // The moving window's right edge near the other's left edge snaps flush too.
    assert_eq!(
        snap_position(Rect::new(0, 0, 50, 50), &[Rect::new(56, 0, 100, 50)], 10),
        (6, 0)
    );
}

#[test]
fn snapping_prefers_the_closest_edge() {
    // Two candidate edges are within the threshold: the left edge is 6 px away, the
    // top edge is 3 px away. The top edge is closer, so only `y` moves.
    let moving = Rect::new(106, 103, 50, 50);
    let others = [Rect::new(0, 0, 100, 50), Rect::new(0, 0, 50, 100)];

    assert_eq!(snap_position(moving, &others, 10), (106, 100));
}

#[test]
fn snapping_with_no_threshold_leaves_the_window_alone() {
    let moving = Rect::new(106, 0, 50, 50);
    assert_eq!(
        snap_position(moving, &[Rect::new(0, 0, 100, 50)], 0),
        (106, 0)
    );
}

#[test]
fn the_window_kind_is_reachable_from_the_host_and_the_model() {
    let from_host: WindowKind = wa_ui::host::WindowKind::Equalizer;
    assert_eq!(from_host, wa_ui::WindowKind::Equalizer);
}

#[test]
fn shading_reduces_a_window_to_its_title_bar() {
    for kind in [
        WindowKind::Main,
        WindowKind::Equalizer,
        WindowKind::Playlist,
        WindowKind::Visualization,
    ] {
        assert_eq!(
            shade_height(kind),
            14,
            "every classic window shares the built-in title bar height"
        );
    }
}
