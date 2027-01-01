//! Main-window rendering, layout and hit-testing.

use std::path::PathBuf;
use std::time::Duration;

use wa_core::{Pan, PlaybackState, StreamFormat, Volume};
use wa_player::{PlayerStatus, RepeatMode};
use wa_ui::{
    ActiveSkin, Color, FocusTarget, HitTarget, MAIN_WINDOW_SIZE, POSITION_SPAN, Rect, Skin,
    SoftwareCanvas, TransportButton, UiAction, UiModel, main_action, main_hit_test, main_layout,
    main_shade_hit_test, render_main, render_main_shaded, shade_layout,
};

mod support;

#[test]
fn the_shade_bar_has_the_classic_geometry() {
    let layout = shade_layout();

    assert_eq!(layout.clock, Rect::new(126, 4, 40, 6));
    assert_eq!(layout.analyser, Rect::new(78, 4, 39, 8));
    assert_eq!(layout.position, Rect::new(226, 4, 17, 7));
    assert_eq!(layout.shade_button, Rect::new(254, 3, 9, 9));
    assert_eq!(layout.close_button, Rect::new(264, 3, 9, 9));
}

#[test]
fn the_shade_bar_background_is_the_drag_handle() {
    // The rest of the bar belongs to the window's drag handle, and a double
    // click on it restores the window.
    assert_eq!(main_shade_hit_test(0, 0), Some(HitTarget::TitleBar));
    assert_eq!(main_shade_hit_test(120, 7), Some(HitTarget::TitleBar));
    assert_eq!(
        main_shade_hit_test(256, 7),
        Some(HitTarget::ShadeButton),
        "the shade button wins over the drag handle"
    );
}

#[test]
fn the_shade_bar_has_six_transport_buttons() {
    let layout = shade_layout();
    let buttons: Vec<Rect> = layout.buttons.iter().map(|(_, rect)| *rect).collect();

    assert_eq!(buttons[0], Rect::new(168, 2, 8, 10));
    assert_eq!(buttons[1], Rect::new(176, 2, 10, 10));
    assert_eq!(buttons[2], Rect::new(186, 2, 9, 10));
    assert_eq!(buttons[3], Rect::new(195, 2, 9, 10));
    assert_eq!(buttons[4], Rect::new(204, 2, 11, 10));
    assert_eq!(buttons[5], Rect::new(215, 2, 10, 10));
}

#[test]
fn the_shade_bar_renders_at_classic_size() {
    let mut canvas = SoftwareCanvas::new(275, 14);
    render_main_shaded(
        &mut canvas,
        &model(Duration::from_secs(65), Some(Duration::from_secs(180))),
        &ActiveSkin::builtin(),
        1,
        true,
        None,
    );

    assert_eq!(canvas.width(), 275);
    assert_eq!(canvas.height(), 14);
    // The clock is drawn inside its box.
    let layout = shade_layout();
    let pixel = canvas
        .pixel(
            u32::try_from(layout.clock.x).expect("x"),
            u32::try_from(layout.clock.y).expect("y"),
        )
        .expect("a pixel");
    assert_eq!(pixel.a, 255);
}

#[test]
fn the_shade_bar_draws_its_transport_buttons() {
    let mut canvas = SoftwareCanvas::new(275, 14);
    render_main_shaded(
        &mut canvas,
        &model(Duration::from_secs(65), Some(Duration::from_secs(180))),
        &ActiveSkin::builtin(),
        1,
        true,
        None,
    );

    let skin = ActiveSkin::builtin();
    let layout = shade_layout();
    for (_, rect) in layout.buttons {
        let pixel = canvas
            .pixel(
                u32::try_from(rect.x).expect("x"),
                u32::try_from(rect.y).expect("y"),
            )
            .expect("a pixel");
        assert!(
            pixel == skin.palette.button || pixel == skin.palette.button_active,
            "the button at {rect:?} is drawn"
        );
    }
}

#[test]
fn the_shade_bar_buttons_are_clickable() {
    assert_eq!(
        main_shade_hit_test(170, 5),
        Some(HitTarget::Button(TransportButton::Previous))
    );
    assert_eq!(
        main_shade_hit_test(180, 5),
        Some(HitTarget::Button(TransportButton::Play))
    );
    assert_eq!(main_shade_hit_test(230, 5), Some(HitTarget::PositionBar));
    assert_eq!(main_shade_hit_test(256, 5), Some(HitTarget::ShadeButton));
}

#[test]
fn the_title_bar_buttons_are_at_the_classic_positions() {
    let skin = Skin::builtin();

    assert_eq!(main_hit_test(6, 3, skin), Some(HitTarget::MenuButton));
    assert_eq!(main_hit_test(244, 3, skin), Some(HitTarget::MinimizeButton));
    assert_eq!(main_hit_test(254, 3, skin), Some(HitTarget::ShadeButton));
    assert_eq!(main_hit_test(264, 3, skin), Some(HitTarget::CloseButton));
}

#[test]
fn the_buttons_win_over_the_title_bar() {
    let skin = Skin::builtin();
    assert_eq!(main_hit_test(20, 3, skin), Some(HitTarget::TitleBar));
}

#[test]
fn a_classic_skin_has_the_title_bar_button_art() {
    let bytes = support::make_zip(&[(
        "titlebar.bmp".to_owned(),
        support::bmp24(344, 87, |_, _| (10, 20, 30)),
    )]);
    let skin = wa_skin::load(&bytes).expect("a classic skin");
    let active = ActiveSkin::from_skin(skin);

    assert!(active.title_bar_art().is_some());
    assert!(active.title_bar_strip(true, false).is_some());
}

#[test]
fn a_modern_skin_has_no_title_bar_button_art() {
    let skin = ActiveSkin::builtin();
    assert!(skin.title_bar_art().is_none());
    assert!(skin.title_bar_strip(true, false).is_none());
}

fn status(position: Duration, duration: Option<Duration>) -> PlayerStatus {
    PlayerStatus {
        state: PlaybackState::Playing,
        position,
        duration,
        track: None,
        track_path: Some(PathBuf::from("/music/artist - song.mp3")),
        current_index: Some(0),
        playlist_length: 1,
        queue_length: 0,
        repeat: RepeatMode::Off,
        shuffle: false,
        volume: Volume::UNITY,
        pan: Pan::CENTER,
        output: StreamFormat::new(48_000, 2).expect("format"),
        output_description: "null sink".to_owned(),
        track_rate: 44_100,
        bitrate: Some(320_000),
    }
}

fn model(position: Duration, duration: Option<Duration>) -> UiModel {
    UiModel::new(status(position, duration))
}

fn rendered(model: &UiModel) -> SoftwareCanvas {
    let mut canvas = SoftwareCanvas::new(MAIN_WINDOW_SIZE.0, MAIN_WINDOW_SIZE.1);
    render_main(
        &mut canvas,
        model,
        &ActiveSkin::builtin(),
        1,
        true,
        false,
        None,
    );
    canvas
}

#[test]
fn the_main_window_renders_at_classic_size() {
    let skin = Skin::builtin();
    let canvas = rendered(&model(Duration::ZERO, Some(Duration::from_secs(100))));
    let layout = main_layout(skin);

    assert_eq!(canvas.width(), 275);
    assert_eq!(canvas.height(), 116);

    for (name, rect) in [
        ("title bar", layout.title_bar),
        ("time display", layout.time_display),
        ("visualiser", layout.visualizer),
        ("position bar", layout.position_bar),
    ] {
        for y in rect.y..rect.bottom() {
            for x in rect.x..rect.right() {
                let pixel = canvas
                    .pixel(u32::try_from(x).expect("x"), u32::try_from(y).expect("y"))
                    .expect("pixel inside the window");
                assert_eq!(pixel.a, 255, "{name} pixel ({x}, {y}) is transparent");
            }
        }
    }

    for (button, rect) in layout.buttons {
        let pixel = canvas
            .pixel(
                u32::try_from(rect.x + rect.width / 2).expect("x"),
                u32::try_from(rect.y + rect.height / 2).expect("y"),
            )
            .expect("pixel");
        assert_eq!(pixel.a, 255, "button {button:?} is not painted");
    }
}

#[test]
fn the_time_display_shows_the_position() {
    let skin = Skin::builtin();
    let layout = main_layout(skin);

    let at_start = rendered(&model(Duration::ZERO, Some(Duration::from_secs(100))));
    let later = rendered(&model(
        Duration::from_secs(65),
        Some(Duration::from_secs(100)),
    ));

    let differs = (layout.time_display.y..layout.time_display.bottom()).any(|y| {
        (layout.time_display.x..layout.time_display.right()).any(|x| {
            at_start.pixel(u32::try_from(x).expect("x"), u32::try_from(y).expect("y"))
                != later.pixel(u32::try_from(x).expect("x"), u32::try_from(y).expect("y"))
        })
    });
    assert!(differs, "the time display must change with the position");

    assert_eq!(
        main_hit_test(layout.time_display.x + 2, layout.time_display.y + 2, skin),
        Some(HitTarget::TimeDisplay)
    );
}

#[test]
fn the_window_follows_the_arrangement_of_the_original() {
    let skin = Skin::builtin();
    let layout = main_layout(skin);

    // The time is at the top left of the window, and the song title is
    // beside it.
    assert!(layout.time_display.x < layout.title.x);
    assert!(layout.time_display.right() <= layout.title.x);
    // The spectrum analyzer is under the time.
    assert!(layout.visualizer.y >= layout.time_display.bottom());
    assert!(layout.visualizer.right() <= layout.title.x);
    // The bitrate and the sample rate are under the song title, and the
    // sliders are under them.
    assert!(layout.info.y >= layout.title.bottom());
    assert!(layout.info.bottom() <= layout.volume.y);
    assert_eq!(layout.info.x, layout.title.x);
    // The window toggles are beside the sliders.
    assert!(layout.pan.right() <= layout.equalizer_toggle.x);
    assert!(layout.equalizer_toggle.right() <= layout.playlist_toggle.x);
    // The position bar is above the transport buttons.
    assert!(layout.position_bar.bottom() <= layout.buttons[0].1.y);
    // The shuffle and repeat buttons are beside the transport buttons.
    assert!(layout.buttons[5].1.right() <= layout.shuffle.x);
    // Nothing reaches below the window.
    for (_, rect) in layout.buttons {
        assert!(rect.bottom() <= 116);
    }
    assert!(layout.position_bar.bottom() <= 116);
    assert!(layout.shuffle.bottom() <= 116);
    assert!(layout.repeat.bottom() <= 116);
}

#[test]
fn the_transport_buttons_are_hit_testable() {
    let skin = Skin::builtin();
    let layout = main_layout(skin);

    for (button, rect) in layout.buttons {
        let centre_x = rect.x + rect.width / 2;
        let centre_y = rect.y + rect.height / 2;
        assert_eq!(
            main_hit_test(centre_x, centre_y, skin),
            Some(HitTarget::Button(button)),
            "the centre of {button:?} must hit that button"
        );
    }

    let (_, first) = layout.buttons[0];
    assert_eq!(
        main_hit_test(first.x - 2, first.y + first.height / 2, skin),
        None,
        "two pixels outside a button must hit nothing"
    );
    assert_eq!(
        main_hit_test(270, 100, skin),
        None,
        "background must hit nothing"
    );
}

#[test]
#[allow(clippy::cast_possible_truncation)]
fn the_position_bar_maps_clicks_to_fractions() {
    let skin = Skin::builtin();
    let bar: Rect = main_layout(skin).position_bar;

    // The classic seeks over the part of the bar that is not under the
    // thumb.
    for (fraction, expected) in [(0.0_f32, 0.0_f32), (0.5, 0.5), (1.0, 1.0)] {
        let x = bar.x + 2 + ((POSITION_SPAN as f32 * fraction).round() as i32);
        match main_action(HitTarget::PositionBar, x, skin) {
            Some(UiAction::Seek(value)) => assert!(
                (value - expected).abs() <= 0.02,
                "click at {fraction} produced {value}, expected {expected}"
            ),
            other => panic!("expected a seek, got {other:?}"),
        }
    }
}

#[test]
fn sliders_clamp_to_their_range() {
    let skin = Skin::builtin();
    let layout = main_layout(skin);

    match main_action(HitTarget::VolumeSlider, layout.volume.x - 50, skin) {
        Some(UiAction::SetVolume(value)) => assert_eq!(value, 0.0),
        other => panic!("expected a volume change, got {other:?}"),
    }
    match main_action(HitTarget::VolumeSlider, layout.volume.right() + 50, skin) {
        Some(UiAction::SetVolume(value)) => assert_eq!(value, 1.0),
        other => panic!("expected a volume change, got {other:?}"),
    }

    match main_action(HitTarget::PanSlider, layout.pan.x - 50, skin) {
        Some(UiAction::SetPan(value)) => assert_eq!(value, -1.0),
        other => panic!("expected a pan change, got {other:?}"),
    }
    match main_action(HitTarget::PanSlider, layout.pan.right() + 50, skin) {
        Some(UiAction::SetPan(value)) => assert_eq!(value, 1.0),
        other => panic!("expected a pan change, got {other:?}"),
    }
}

#[test]
fn transport_buttons_produce_their_commands() {
    let skin = Skin::builtin();

    let expected = [
        (TransportButton::Previous, UiAction::Previous),
        (TransportButton::Play, UiAction::Play),
        (TransportButton::Pause, UiAction::Pause),
        (TransportButton::Stop, UiAction::Stop),
        (TransportButton::Next, UiAction::Next),
        (TransportButton::Eject, UiAction::OpenFiles),
    ];

    for (button, action) in expected {
        let produced = main_action(HitTarget::Button(button), 0, skin);
        assert_eq!(
            produced.as_ref(),
            Some(&action),
            "{button:?} must produce {action:?}"
        );
    }

    assert_eq!(
        main_action(HitTarget::ShuffleToggle, 0, skin),
        Some(UiAction::ToggleShuffle)
    );
    assert_eq!(
        main_action(HitTarget::RepeatToggle, 0, skin),
        Some(UiAction::CycleRepeat)
    );
    assert_eq!(
        main_action(HitTarget::TimeDisplay, 0, skin),
        Some(UiAction::ToggleTimeMode)
    );
    assert_eq!(main_action(HitTarget::TitleBar, 0, skin), None);
    assert_eq!(main_action(HitTarget::Visualizer, 0, skin), None);
}

#[test]
fn the_builtin_skin_validates() {
    Skin::builtin()
        .validate()
        .expect("the built-in skin is valid");
}

#[test]
fn an_invalid_skin_is_rejected() {
    let mut skin = *Skin::builtin();
    skin.title_bar_height = -4;
    assert!(skin.validate().is_err(), "a negative title bar must fail");

    let mut skin = *Skin::builtin();
    skin.background = Color::rgba(0, 0, 0, 128);
    assert!(
        skin.validate().is_err(),
        "a translucent background must fail"
    );
}

#[test]
fn rendering_is_deterministic() {
    let model = model(Duration::from_secs(42), Some(Duration::from_secs(180)));

    let first = rendered(&model);
    let second = rendered(&model);

    assert_eq!(first.pixels(), second.pixels());
}

#[test]
fn rendering_at_scale_covers_the_whole_surface() {
    let model = model(Duration::from_secs(42), Some(Duration::from_secs(180)));
    let mut canvas = SoftwareCanvas::new(MAIN_WINDOW_SIZE.0 * 2, MAIN_WINDOW_SIZE.1 * 2);

    render_main(
        &mut canvas,
        &model,
        &ActiveSkin::builtin(),
        2,
        true,
        false,
        None,
    );

    let transparent = canvas
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] != 255)
        .count();
    assert_eq!(transparent, 0, "a scaled render must paint every pixel");
}

#[test]
fn no_two_widgets_overlap() {
    let skin = Skin::builtin();
    let layout = main_layout(skin);

    let mut rects: Vec<(&str, Rect)> = vec![
        ("title bar", layout.title_bar),
        ("time display", layout.time_display),
        ("title", layout.title),
        ("info", layout.info),
        ("visualiser", layout.visualizer),
        ("position bar", layout.position_bar),
        ("volume", layout.volume),
        ("pan", layout.pan),
        ("shuffle", layout.shuffle),
        ("repeat", layout.repeat),
        ("equalizer toggle", layout.equalizer_toggle),
        ("playlist toggle", layout.playlist_toggle),
    ];
    for (button, rect) in layout.buttons {
        rects.push(("button", rect));
        let _ = button;
    }

    for (index, (name, rect)) in rects.iter().enumerate() {
        for (other_name, other) in rects.iter().skip(index + 1) {
            assert!(
                rect.intersect(other).is_none(),
                "{name} {rect:?} overlaps {other_name} {other:?}"
            );
        }
    }
}

#[test]
fn the_focus_ring_is_drawn_around_the_focused_widget() {
    let skin = Skin::builtin();
    let layout = main_layout(skin);

    let mut focused = model(Duration::ZERO, Some(Duration::from_secs(100)));
    focused.focus = Some(FocusTarget::Play);
    let canvas = rendered(&focused);

    let (_, play) = layout.buttons[1];
    let ring = Rect::new(play.x - 1, play.y - 1, play.width + 2, play.height + 2);
    for (x, y) in [
        (ring.x, ring.y),
        (ring.right() - 1, ring.y),
        (ring.x, ring.bottom() - 1),
        (ring.right() - 1, ring.bottom() - 1),
    ] {
        assert_eq!(
            canvas.pixel(u32::try_from(x).expect("x"), u32::try_from(y).expect("y")),
            Some(skin.focus),
            "the focus ring must be drawn at ({x}, {y})"
        );
    }

    let plain = rendered(&model(Duration::ZERO, Some(Duration::from_secs(100))));
    assert_ne!(
        plain.pixel(
            u32::try_from(ring.x).expect("x"),
            u32::try_from(ring.y).expect("y")
        ),
        Some(skin.focus),
        "without a focus there is no ring"
    );
}

#[test]
fn every_widget_fits_inside_the_window() {
    let skin = Skin::builtin();
    let layout = main_layout(skin);
    let window = Rect::new(
        0,
        0,
        i32::try_from(MAIN_WINDOW_SIZE.0).expect("width"),
        i32::try_from(MAIN_WINDOW_SIZE.1).expect("height"),
    );

    let mut rects = vec![
        layout.title_bar,
        layout.time_display,
        layout.title,
        layout.info,
        layout.visualizer,
        layout.position_bar,
        layout.volume,
        layout.pan,
        layout.shuffle,
        layout.repeat,
        layout.equalizer_toggle,
        layout.playlist_toggle,
    ];
    rects.extend(layout.buttons.iter().map(|(_, rect)| *rect));

    for rect in rects {
        assert_eq!(
            rect.intersect(&window),
            Some(rect),
            "{rect:?} must lie inside the window"
        );
    }
}
