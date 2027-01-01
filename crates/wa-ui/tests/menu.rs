//! The main menu, ported from the original Winamp's main menu.

use wa_player::RepeatMode;
use wa_ui::menu::{
    BINDINGS, MenuBindingAction, MenuCommand, MenuContext, MenuItem, MenuMetrics, MenuState,
    draw_menu, hit_test_menu, layout_menu, main_menu, menu_outcome,
};
use wa_ui::model::TimeMode;
use wa_ui::{Skin, SoftwareCanvas};

fn context() -> MenuContext {
    MenuContext {
        time_mode: TimeMode::Elapsed,
        always_on_top: false,
        double_size: false,
        easy_move: false,
        repeat: RepeatMode::Off,
        shuffle: false,
    }
}

/// The labels of a menu level, in order; a separator is `None`.
fn labels(items: &[MenuItem]) -> Vec<Option<String>> {
    items
        .iter()
        .map(|item| match item {
            MenuItem::Separator => None,
            MenuItem::Command(command) | MenuItem::Submenu { command, .. } => {
                Some(command.label().key().to_owned())
            }
        })
        .collect()
}

/// The commands of a menu level, in order; separators are `None`.
fn commands(items: &[MenuItem]) -> Vec<Option<MenuCommand>> {
    items
        .iter()
        .map(|item| match item {
            MenuItem::Separator => None,
            MenuItem::Command(command) | MenuItem::Submenu { command, .. } => Some(*command),
        })
        .collect()
}

/// The submenu with the command `command`, or panics.
fn submenu(items: &[MenuItem], command: MenuCommand) -> &[MenuItem] {
    items
        .iter()
        .find_map(|item| match item {
            MenuItem::Submenu {
                command: found,
                items,
            } if *found == command => Some(items.as_slice()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("submenu {command:?} is missing"))
}

#[test]
fn the_root_menu_matches_the_originals_shape() {
    let items = main_menu(&context());
    assert_eq!(
        labels(&items),
        vec![
            Some("menu_about".to_owned()),
            None,
            Some("menu_play".to_owned()),
            Some("menu_view_file_info".to_owned()),
            Some("menu_bookmarks".to_owned()),
            None,
            Some("menu_main_window".to_owned()),
            Some("menu_playlist_editor".to_owned()),
            Some("menu_equalizer".to_owned()),
            Some("menu_video".to_owned()),
            None,
            Some("menu_options".to_owned()),
            Some("menu_playback".to_owned()),
            Some("menu_visualization".to_owned()),
            Some("menu_skins".to_owned()),
            None,
            Some("menu_help".to_owned()),
            None,
            Some("menu_exit".to_owned()),
        ]
    );
}

#[test]
fn the_play_submenu_holds_file_url_folder_a_separator_and_bookmark() {
    let items = main_menu(&context());
    let play = submenu(&items, MenuCommand::Play);
    assert_eq!(
        commands(play),
        vec![
            Some(MenuCommand::File),
            Some(MenuCommand::Url),
            Some(MenuCommand::Folder),
            None,
            Some(MenuCommand::Bookmark),
        ]
    );
    let bookmark = submenu(play, MenuCommand::Bookmark);
    assert_eq!(commands(bookmark), vec![Some(MenuCommand::NoBookmarks)]);
}

#[test]
fn the_options_submenu_holds_its_entries_in_order() {
    let items = main_menu(&context());
    let options = submenu(&items, MenuCommand::Options);
    assert_eq!(
        commands(options),
        vec![
            Some(MenuCommand::Preferences),
            Some(MenuCommand::Skins),
            None,
            Some(MenuCommand::TimeElapsed),
            Some(MenuCommand::TimeRemaining),
            None,
            Some(MenuCommand::AlwaysOnTop),
            Some(MenuCommand::DoubleSize),
            Some(MenuCommand::EasyMove),
            None,
            Some(MenuCommand::Repeat),
            Some(MenuCommand::Shuffle),
        ]
    );
}

#[test]
fn the_playback_submenu_holds_the_transport_and_jump_entries_in_order() {
    let items = main_menu(&context());
    let playback = submenu(&items, MenuCommand::Playback);
    assert_eq!(
        commands(playback),
        vec![
            Some(MenuCommand::Previous),
            Some(MenuCommand::PlayItem),
            Some(MenuCommand::Pause),
            Some(MenuCommand::Stop),
            Some(MenuCommand::Next),
            None,
            Some(MenuCommand::StopFadeout),
            Some(MenuCommand::StopAfterCurrent),
            Some(MenuCommand::BackFiveSeconds),
            Some(MenuCommand::ForwardFiveSeconds),
            Some(MenuCommand::StartOfList),
            Some(MenuCommand::EndOfList),
            Some(MenuCommand::TenTracksBack),
            Some(MenuCommand::TenTracksForward),
            None,
            Some(MenuCommand::JumpToTime),
            Some(MenuCommand::JumpToFile),
        ]
    );
}

#[test]
fn the_skins_submenu_appears_under_options_and_at_the_root() {
    let items = main_menu(&context());
    let root = submenu(&items, MenuCommand::Skins);
    let options = submenu(&items, MenuCommand::Options);
    let under_options = submenu(options, MenuCommand::Skins);
    assert_eq!(root, under_options);
    assert_eq!(
        commands(root),
        vec![
            Some(MenuCommand::SkinBrowser),
            Some(MenuCommand::GetMoreSkins),
            None,
            Some(MenuCommand::WinampClassic),
        ]
    );
}

#[test]
fn the_unsupported_leaves_are_disabled() {
    let items = main_menu(&context());
    let about = items.first().expect("the first entry");
    assert!(matches!(about, MenuItem::Command(MenuCommand::About)));
    assert_eq!(MenuCommand::About.state(&context()), MenuState::Disabled);
    assert_eq!(MenuCommand::Exit.state(&context()), MenuState::Enabled);
}

#[test]
fn the_state_follows_the_application() {
    let mut context = context();
    assert_eq!(MenuCommand::Shuffle.state(&context), MenuState::Enabled);
    context.shuffle = true;
    assert_eq!(MenuCommand::Shuffle.state(&context), MenuState::Checked);

    context.repeat = RepeatMode::All;
    assert_eq!(MenuCommand::Repeat.state(&context), MenuState::Checked);

    context.time_mode = TimeMode::Remaining;
    assert_eq!(
        MenuCommand::TimeRemaining.state(&context),
        MenuState::Checked
    );
    assert_eq!(MenuCommand::TimeElapsed.state(&context), MenuState::Enabled);
}

#[test]
fn a_disabled_leaf_has_no_outcome() {
    assert!(menu_outcome(MenuCommand::About, &context()).is_none());
    assert!(menu_outcome(MenuCommand::Exit, &context()).is_some());
}

#[test]
fn the_menu_is_as_wide_as_its_longest_label() {
    let items = main_menu(&context());
    let metrics = MenuMetrics::default();
    let layout = layout_menu(&items, &metrics);

    let longest = items
        .iter()
        .filter_map(|item| match item {
            MenuItem::Command(command) | MenuItem::Submenu { command, .. } => Some(*command),
            MenuItem::Separator => None,
        })
        .map(|command| {
            let label = wa_ui::strings::current(command.label());
            let accelerator = command.accelerator_text().unwrap_or_default();
            wa_ui::widgets::text_width(label) + wa_ui::widgets::text_width(accelerator)
        })
        .max()
        .expect("a label");

    assert!(layout.width >= longest, "the menu is too narrow");
    assert!(layout.width >= metrics.min_width);
}

#[test]
fn a_click_finds_the_item_under_it() {
    let items = main_menu(&context());
    let layout = layout_menu(&items, &MenuMetrics::default());

    assert_eq!(hit_test_menu(&layout, 0, 0), None);
    assert_eq!(
        hit_test_menu(&layout, layout.width - 1, layout.height - 1),
        None
    );

    let first = layout.items.first().expect("the first item");
    assert_eq!(hit_test_menu(&layout, first.x + 1, first.y + 1), Some(0));
}

#[test]
fn a_separator_cannot_be_clicked() {
    let items = main_menu(&context());
    let layout = layout_menu(&items, &MenuMetrics::default());

    let separator = items
        .iter()
        .position(|item| matches!(item, MenuItem::Separator))
        .expect("a separator");
    let rect = layout.items[separator];

    assert_eq!(hit_test_menu(&layout, rect.x, rect.y), None);
}

#[test]
fn the_hovered_item_is_highlighted() {
    let items = main_menu(&context());
    let layout = layout_menu(&items, &MenuMetrics::default());
    let mut canvas = SoftwareCanvas::new(
        u32::try_from(layout.width).expect("width"),
        u32::try_from(layout.height).expect("height"),
    );

    draw_menu(
        &mut canvas,
        &items,
        &layout,
        (0, 0),
        &context(),
        Some(0),
        Skin::builtin(),
    );

    let hovered = layout.items[0];
    let pixel = canvas
        .pixel(
            u32::try_from(hovered.x).expect("x"),
            u32::try_from(hovered.y).expect("y"),
        )
        .expect("a pixel");
    assert_eq!(pixel, Skin::builtin().button_active);
}

#[test]
fn a_level_is_drawn_at_its_origin() {
    let items = main_menu(&context());
    let layout = layout_menu(&items, &MenuMetrics::default());
    let origin = (10, 20);
    let mut canvas = SoftwareCanvas::new(
        u32::try_from(layout.width + 20).expect("width"),
        u32::try_from(layout.height + 30).expect("height"),
    );

    draw_menu(
        &mut canvas,
        &items,
        &layout,
        origin,
        &context(),
        None,
        Skin::builtin(),
    );

    // The frame of the level is drawn at its origin.
    let frame = canvas.pixel(10, 20).expect("a pixel");
    assert_eq!(frame, Skin::builtin().background);
    // The canvas' corner is outside the level, so it keeps its own colour.
    let corner = canvas.pixel(0, 0).expect("a pixel");
    assert_ne!(corner, Skin::builtin().background);
}

#[test]
fn the_binding_table_binds_what_the_hints_promise() {
    for binding in BINDINGS {
        let MenuBindingAction::Command(command) = binding.action else {
            continue;
        };
        assert_eq!(
            command.accelerator(),
            Some(binding.accelerator),
            "the hint and the binding disagree for {command:?}"
        );
    }
}
