//! Pure layout logic for the winit host: docking, snapping and shading.
//!
//! No window is created; these tests exercise the geometry decisions the host makes.

use std::time::Duration;

use wa_ui::{
    MAIN_WINDOW_SIZE, MenuBindingAction, MenuCommand, MenuLevelRect, MenuOpenState, MenuPopupRect,
    Rect, SHADE_WINDOW_SIZE, WindowKind, binding_for, clamped_index, docked_layout,
    gpu_path_verdict, group_places, menu_popup_position, menu_tree_bounds, moved_by_the_user,
    popup_target, shade_height, snap_position, snap_target, submenu_offset, submenu_opens_left,
};

#[test]
fn the_bindings_cover_the_originals_shortcuts() {
    use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};

    let cases = [
        (
            "l",
            ModifiersState::empty(),
            MenuBindingAction::Command(MenuCommand::File),
        ),
        (
            "a",
            ModifiersState::CONTROL,
            MenuBindingAction::Command(MenuCommand::AlwaysOnTop),
        ),
        (
            "t",
            ModifiersState::CONTROL,
            MenuBindingAction::ToggleTimeMode,
        ),
        (
            "z",
            ModifiersState::empty(),
            MenuBindingAction::Command(MenuCommand::Previous),
        ),
    ];

    for (character, modifiers, expected) in cases {
        let key = Key::Character(character.into());
        assert_eq!(
            binding_for(&key, PhysicalKey::Code(KeyCode::KeyA), modifiers),
            Some(expected)
        );
    }
}

#[test]
fn alt_f4_quits() {
    use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

    let key = Key::Named(NamedKey::F4);
    assert_eq!(
        binding_for(&key, PhysicalKey::Code(KeyCode::KeyA), ModifiersState::ALT),
        Some(MenuBindingAction::Command(MenuCommand::Exit))
    );
}

#[test]
fn only_the_keypad_ten_tracks_keys_are_bound() {
    use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};

    // The original binds the numeric keypad's 1 and 3, not the number row's.
    let keypad = PhysicalKey::Code(KeyCode::Numpad1);
    assert_eq!(
        binding_for(&Key::Character("1".into()), keypad, ModifiersState::empty()),
        Some(MenuBindingAction::Command(MenuCommand::TenTracksBack))
    );
    let number_row = PhysicalKey::Code(KeyCode::Digit1);
    assert_eq!(
        binding_for(
            &Key::Character("1".into()),
            number_row,
            ModifiersState::empty()
        ),
        None
    );
}

#[test]
fn a_disabled_shortcut_is_not_bound() {
    use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};

    // Ctrl+L is the URL entry, which rustamp cannot perform, so it is free.
    let key = Key::Character("l".into());
    assert_eq!(
        binding_for(
            &key,
            PhysicalKey::Code(KeyCode::KeyA),
            ModifiersState::CONTROL
        ),
        None
    );
}

#[test]
fn a_menu_near_the_edge_stays_on_the_screen() {
    // The menu is 100 wide and 200 high on an 800x600 screen.
    assert_eq!(
        menu_popup_position((750, 500), (100, 200), (800, 600)),
        (700, 400)
    );
    assert_eq!(
        menu_popup_position((10, 10), (100, 200), (800, 600)),
        (10, 10)
    );
}

#[test]
fn the_deepest_popup_under_the_point_wins() {
    let popups = vec![
        MenuPopupRect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        },
        MenuPopupRect {
            x: 100,
            y: 0,
            width: 80,
            height: 60,
        },
    ];
    assert_eq!(popup_target(&popups, (110, 10)), Some(1));
    assert_eq!(popup_target(&popups, (10, 10)), Some(0));
    assert_eq!(popup_target(&popups, (500, 500)), None);
}

#[test]
fn the_menu_button_toggles_the_menu() {
    // The menu is closed: the button opens it.
    assert!(MenuOpenState::Closed.opens_on_press());
    // The menu is open: the button closes it.
    assert!(!MenuOpenState::Open.opens_on_press());
}

#[test]
fn a_submenu_opens_beside_the_entry_that_opened_it() {
    // The root of the tree is 90 wide and starts at the button.
    let root = MenuLevelRect {
        offset: (0, 0),
        size: (90, 120),
    };

    // The entry that opens the submenu is the fourth one, 40 pixels down.
    let offset = submenu_offset(&root, 40, 70, false);

    assert_eq!(
        offset,
        (90, 40),
        "the submenu must open to the right of its parent, at the entry"
    );
}

#[test]
fn a_submenu_that_does_not_fit_opens_to_the_left_of_its_parent() {
    // The parent starts 700 pixels from the left edge of an 800 wide screen
    // and the submenu is 200 wide: it does not fit on the right.
    assert!(submenu_opens_left(700, 90, 200, 1, 0, 800));
    // On the left there is room, so the submenu goes there.
    assert_eq!(
        submenu_offset(
            &MenuLevelRect {
                offset: (700, 0),
                size: (90, 120),
            },
            40,
            200,
            true,
        ),
        (500, 40),
        "the submenu must open to the left of its parent"
    );
}

#[test]
fn a_submenu_that_fits_stays_to_the_right_of_its_parent() {
    assert!(!submenu_opens_left(100, 90, 70, 1, 0, 800));
    // The submenu does not fit on the right of a narrow screen, and there is
    // no room on the left either, so it opens to the right all the same.
    assert!(!submenu_opens_left(100, 90, 200, 1, 0, 250));
}

#[test]
fn the_tree_reaches_from_the_button_to_the_farthest_level() {
    let levels = [
        MenuLevelRect {
            offset: (0, 0),
            size: (90, 120),
        },
        MenuLevelRect {
            offset: (90, 40),
            size: (70, 60),
        },
    ];

    let bounds = menu_tree_bounds(levels.iter().copied());
    assert_eq!(bounds.origin, (0, 0));
    assert_eq!(bounds.size, (160, 120));

    // A submenu that opens to the left of the button grows the tree to the
    // left of it.
    let bounds = menu_tree_bounds([
        levels[0],
        MenuLevelRect {
            offset: (-70, 40),
            size: (70, 60),
        },
    ]);
    assert_eq!(bounds.origin, (-70, 0));
    assert_eq!(bounds.size, (160, 120));
}

#[test]
fn a_tree_without_levels_has_no_bounds() {
    let bounds = menu_tree_bounds([]);
    assert_eq!(bounds.origin, (0, 0));
    assert_eq!(bounds.size, (0, 0));
}

#[test]
fn a_playlist_offset_is_clamped_to_the_playlist() {
    assert_eq!(clamped_index(0, 1, -10), Some(0));
    assert_eq!(clamped_index(2, 5, -10), Some(0));
    assert_eq!(clamped_index(2, 5, 10), Some(4));
    assert_eq!(clamped_index(2, 5, 1), Some(3));
    assert_eq!(clamped_index(0, 0, 1), None);
}

#[test]
fn docked_windows_stack_vertically_without_gaps() {
    let layout = docked_layout((10, 20), 1, MAIN_WINDOW_SIZE.1);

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
    let plain = docked_layout((10, 20), 1, MAIN_WINDOW_SIZE.1);
    let doubled = docked_layout((10, 20), 2, MAIN_WINDOW_SIZE.1);

    assert_eq!(doubled.main, Rect::new(10, 20, 550, 232));
    assert_eq!(doubled.eq.y, 20 + 232);
    assert_eq!(doubled.playlist.y, 20 + 464);
    assert_eq!(doubled.vis.y, 20 + 928);
    assert_eq!(doubled.vis.height, 232);

    assert_eq!(doubled.main.width, plain.main.width * 2);
    assert_eq!(doubled.playlist.height, plain.playlist.height * 2);
}

#[test]
fn a_shaded_main_window_moves_the_stack_up() {
    let layout = docked_layout((10, 20), 1, SHADE_WINDOW_SIZE.1);

    assert_eq!(layout.main, Rect::new(10, 20, 275, 14));
    assert_eq!(layout.eq.y, layout.main.bottom());
    assert_eq!(layout.playlist.y, layout.eq.bottom());
    assert_eq!(layout.vis.y, layout.playlist.bottom());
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
fn snapping_moves_both_axes() {
    // The window stands beside the first one and above the second: the
    // original lines the edges of the windows up in both directions.
    let moving = Rect::new(106, 13, 50, 50);
    let others = [Rect::new(0, 0, 100, 50), Rect::new(100, 60, 100, 50)];

    // The left edge snaps to the right edge of the first window, and the
    // bottom edge to the top edge of the second one.
    assert_eq!(snap_position(moving, &others, 10), (100, 10));
}

#[test]
fn snapping_leaves_a_window_that_is_dragged_against_nothing() {
    // The window is far from the other one: it must not jump across the
    // screen to line up with it.
    let moving = Rect::new(106, 103, 50, 50);
    let others = [Rect::new(0, 0, 100, 50), Rect::new(0, 0, 50, 100)];

    assert_eq!(snap_position(moving, &others, 10), (106, 103));
}

#[test]
fn snapping_names_the_window_it_snapped_to() {
    let moving = Rect::new(106, 0, 50, 50);
    let others = [Rect::new(0, 0, 100, 50), Rect::new(300, 0, 100, 50)];

    let (place, neighbour) = snap_target(moving, &others, 10);
    assert_eq!(place, (100, 0));
    assert_eq!(neighbour, Some(0));

    // A window that is not near another one snaps to nothing.
    let (place, neighbour) = snap_target(Rect::new(200, 0, 50, 50), &others, 10);
    assert_eq!(place, (200, 0));
    assert_eq!(neighbour, None);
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
fn a_gpu_path_that_is_too_slow_gives_way_to_the_software_canvas() {
    // The first frames carry the warm-up of the driver: they say nothing
    // about the frames that follow.
    let mut average = Duration::ZERO;
    let mut frames = 0;
    for _ in 0..3 {
        let (next, too_slow) = gpu_path_verdict(average, frames, Duration::from_secs(5));
        assert!(!too_slow);
        average = next;
        frames += 1;
    }

    // A frame that keeps the pointer waiting gives the GPU path up.
    let (average, too_slow) = gpu_path_verdict(average, frames, Duration::from_millis(50));
    assert!(too_slow);
    assert!(average > Duration::from_millis(16));

    // A fast path keeps the GPU path.
    let mut average = Duration::ZERO;
    let mut frames = 0;
    while frames < 4 {
        let (next, too_slow) = gpu_path_verdict(average, frames, Duration::from_millis(2));
        assert!(!too_slow);
        average = next;
        frames += 1;
    }
}

#[test]
fn the_windows_of_the_group_move_with_the_dragged_one() {
    let places = [(0, 0), (100, 0), (200, 0)];
    let groups = [1, 1, 2];

    let moved = group_places(&places, &groups, 1, (10, 20));
    assert_eq!(moved, [(10, 20), (110, 20), (200, 0)]);

    // A window of its own group moves alone.
    let moved = group_places(&places, &groups, 2, (10, 20));
    assert_eq!(moved, [(0, 0), (100, 0), (210, 20)]);
}

#[test]
fn the_move_of_the_application_itself_is_left_alone() {
    // The window system answers the move of the application with a move
    // event. Following it would move the window again, for ever.
    assert!(!moved_by_the_user((100, 100), (100, 100)));
    assert!(!moved_by_the_user((100, 100), (101, 100)));
    assert!(!moved_by_the_user((100, 100), (100, 99)));

    // A move of the user is followed.
    assert!(moved_by_the_user((100, 100), (106, 100)));
    assert!(moved_by_the_user((100, 100), (100, 106)));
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
