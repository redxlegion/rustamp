//! Playlist, equalizer and visualisation window rendering and hit-testing.

use std::path::PathBuf;
use std::time::Duration;

use wa_core::{Pan, PlaybackState, StreamFormat, Volume};
use wa_player::{PlayerStatus, RepeatMode};
use wa_plugin_host::VisBuffer;
use wa_ui::widgets::{analyser_fraction, grouped_bands};
use wa_ui::{
    ActiveSkin, EQ_WINDOW_SIZE, HitTarget, PLAYLIST_ROW_HEIGHT, PLAYLIST_WINDOW_SIZE,
    PlaylistButton, PlaylistRow, Rect, Skin, SoftwareCanvas, UiAction, UiModel, VIS_WINDOW_SIZE,
    equalizer_action, equalizer_hit_test, equalizer_layout, playlist_action, playlist_hit_test,
    playlist_layout, render_equalizer, render_playlist, render_visualization,
    visualization_hit_test, visualization_layout,
};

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

fn playlist_model() -> UiModel {
    let mut model = UiModel::new(status(
        Duration::from_secs(12),
        Some(Duration::from_secs(120)),
    ));
    model.playlist = vec![
        PlaylistRow {
            index: 0,
            title: "First track".to_owned(),
            length: Some(Duration::from_secs(110)),
            playing: false,
        },
        PlaylistRow {
            index: 1,
            title: "Second track".to_owned(),
            length: Some(Duration::from_secs(90)),
            playing: false,
        },
        PlaylistRow {
            index: 2,
            title: "Third track".to_owned(),
            length: Some(Duration::from_secs(95)),
            playing: true,
        },
    ];
    model.selected = vec![1];
    model
}

fn rendered_playlist(model: &UiModel) -> SoftwareCanvas {
    let mut canvas = SoftwareCanvas::new(PLAYLIST_WINDOW_SIZE.0, PLAYLIST_WINDOW_SIZE.1);
    render_playlist(&mut canvas, model, &ActiveSkin::builtin(), 1, false);
    canvas
}

fn rendered_equalizer(model: &UiModel) -> SoftwareCanvas {
    let mut canvas = SoftwareCanvas::new(EQ_WINDOW_SIZE.0, EQ_WINDOW_SIZE.1);
    render_equalizer(&mut canvas, model, &ActiveSkin::builtin(), 1, false);
    canvas
}

fn rendered_visualization(model: &UiModel) -> SoftwareCanvas {
    let mut canvas = SoftwareCanvas::new(VIS_WINDOW_SIZE.0, VIS_WINDOW_SIZE.1);
    render_visualization(&mut canvas, model, &ActiveSkin::builtin(), 1, None, false);
    canvas
}

fn pixel_at(canvas: &SoftwareCanvas, rect: Rect) -> wa_ui::Color {
    canvas
        .pixel(
            u32::try_from(rect.x).expect("x"),
            u32::try_from(rect.y).expect("y"),
        )
        .expect("pixel inside the window")
}

#[test]
fn the_playlist_lists_the_tracks_it_is_given() {
    let model = playlist_model();
    let layout = playlist_layout();
    let canvas = rendered_playlist(&model);

    assert_eq!(canvas.width(), 275);
    assert_eq!(canvas.height(), 232);

    for (row_index, row) in model.playlist.iter().enumerate() {
        let rect = Rect::new(
            layout.list.x + 1,
            layout.list.y + i32::try_from(row_index).unwrap_or(0) * 16 + 1,
            1,
            1,
        );
        assert_eq!(
            pixel_at(&canvas, rect).a,
            255,
            "playlist row {} is not painted",
            row.index
        );
        let _ = row;
    }

    let unselected = pixel_at(
        &canvas,
        Rect::new(layout.list.x + 1, layout.list.y + 1, 1, 1),
    );
    let selected = pixel_at(
        &canvas,
        Rect::new(layout.list.x + 1, layout.list.y + 17, 1, 1),
    );
    let playing = pixel_at(
        &canvas,
        Rect::new(layout.list.x + 1, layout.list.y + 33, 1, 1),
    );

    assert_ne!(selected, unselected, "selected row must differ");
    assert_ne!(playing, unselected, "playing row must differ");
    assert_ne!(selected, playing, "selected and playing rows must differ");
}

#[test]
fn playlist_scrolling_stays_in_range() {
    let mut model = UiModel::new(status(Duration::ZERO, Some(Duration::from_secs(10))));
    model.playlist = (0..30)
        .map(|index| PlaylistRow {
            index,
            title: format!("Track {index}"),
            length: Some(Duration::from_secs(60)),
            playing: index == 29,
        })
        .collect();
    model.scroll = usize::MAX;

    let layout = playlist_layout();
    let canvas = rendered_playlist(&model);

    let first_row_y = layout.list.y + 2;
    // The last row that fits in the list.
    let rows = layout.list.height / PLAYLIST_ROW_HEIGHT;
    let last_row_y = layout.list.y + (rows - 1) * PLAYLIST_ROW_HEIGHT + 2;
    // The classic draws its buttons over the bottom left of the track list,
    // so the rows are hit to the right of them.
    let x = layout.list.x + 160;
    let first = playlist_hit_test(x, first_row_y, &model);
    let last = playlist_hit_test(x, last_row_y, &model);

    assert!(
        matches!(first, Some(HitTarget::PlaylistRow(index)) if (1..30).contains(&index)),
        "first visible row must be in range, got {first:?}"
    );
    assert_eq!(
        last,
        Some(HitTarget::PlaylistRow(29)),
        "last visible row must be the final playlist row"
    );

    // Rendered rows are all inside the playlist window.
    for y in layout.list.y..layout.list.bottom() {
        let pixel = canvas
            .pixel(1, u32::try_from(y).expect("y"))
            .expect("pixel");
        assert_eq!(pixel.a, 255, "playlist pixel (1, {y}) is transparent");
    }
}

#[test]
fn double_clicking_a_row_plays_it() {
    let skin = Skin::builtin();
    let model = playlist_model();
    let layout = playlist_layout();

    let x = layout.list.x + 2;
    let y = layout.list.y + 2 * 16 + 2;
    let target = playlist_hit_test(x, y, &model);

    assert_eq!(target, Some(HitTarget::PlaylistRow(2)));
    assert_eq!(
        playlist_action(target.unwrap(), x, y, skin),
        Some(UiAction::PlayIndex(2))
    );
}

#[test]
fn the_equalizer_exposes_eleven_sliders() {
    let skin = Skin::builtin();
    let layout = equalizer_layout(skin);

    let preamp_x = layout.preamp.x + layout.preamp.width / 2;
    let preamp_y = layout.preamp.y + layout.preamp.height / 2;
    assert_eq!(
        equalizer_hit_test(preamp_x, preamp_y, skin),
        Some(HitTarget::EqPreamp)
    );
    assert!(matches!(
        equalizer_action(HitTarget::EqPreamp, preamp_x, preamp_y, skin),
        Some(UiAction::SetEqPreamp(_))
    ));

    for (index, rect) in layout.bands.iter().enumerate() {
        let x = rect.x + rect.width / 2;
        let y = rect.y + rect.height / 2;
        assert_eq!(
            equalizer_hit_test(x, y, skin),
            Some(HitTarget::EqBand(index)),
            "band {index} must be hit-testable"
        );
        assert!(matches!(
            equalizer_action(HitTarget::EqBand(index), x, y, skin),
            Some(UiAction::SetEqBand(i, _)) if i == index
        ));
    }

    assert_eq!(equalizer_hit_test(274, 100, skin), None);
    assert_eq!(equalizer_action(HitTarget::TitleBar, 0, 0, skin), None);
}

#[test]
fn equalizer_sliders_clamp_to_plus_minus_twelve_db() {
    let skin = Skin::builtin();
    let layout = equalizer_layout(skin);

    for y in [layout.preamp.y - 100, layout.preamp.bottom() + 100] {
        let action = equalizer_action(HitTarget::EqPreamp, layout.preamp.x, y, skin);
        match action {
            Some(UiAction::SetEqPreamp(db)) => assert!(db.abs() <= 12.0 + f32::EPSILON),
            other => panic!("expected preamp action, got {other:?}"),
        }
    }

    assert!(matches!(
        equalizer_action(
            HitTarget::EqPreamp,
            layout.preamp.x,
            layout.preamp.y - 100,
            skin
        ),
        Some(UiAction::SetEqPreamp(db)) if (db - 12.0).abs() < 1e-3
    ));
    assert!(matches!(
        equalizer_action(
            HitTarget::EqPreamp,
            layout.preamp.x,
            layout.preamp.bottom() + 100,
            skin
        ),
        Some(UiAction::SetEqPreamp(db)) if (db + 12.0).abs() < 1e-3
    ));

    for (index, rect) in layout.bands.iter().enumerate() {
        assert!(matches!(
            equalizer_action(HitTarget::EqBand(index), rect.x, rect.y - 100, skin),
            Some(UiAction::SetEqBand(i, db)) if i == index && (db - 12.0).abs() < 1e-3
        ));
        assert!(matches!(
            equalizer_action(HitTarget::EqBand(index), rect.x, rect.bottom() + 100, skin),
            Some(UiAction::SetEqBand(i, db)) if i == index && (db + 12.0).abs() < 1e-3
        ));
    }
}

#[test]
fn the_playlist_has_the_originals_buttons() {
    let model = playlist_model();

    // The classic draws add, remove, select and misc at the bottom left of
    // the window, and the list button at the bottom right.
    for (button, x) in [
        (PlaylistButton::Add, 14),
        (PlaylistButton::Remove, 43),
        (PlaylistButton::Select, 72),
        (PlaylistButton::Misc, 101),
    ] {
        assert_eq!(
            playlist_hit_test(x, 232 - 66 + 9, &model),
            Some(HitTarget::PlaylistButton(button)),
            "the {button:?} button"
        );
    }
    assert_eq!(
        playlist_hit_test(231, 232 - 66 + 9, &model),
        Some(HitTarget::PlaylistButton(PlaylistButton::List)),
        "the list button"
    );
}

#[test]
fn the_equalizer_has_its_on_and_auto_buttons() {
    let skin = Skin::builtin();
    let layout = equalizer_layout(skin);

    assert_eq!(
        equalizer_hit_test(layout.on_button.x + 2, layout.on_button.y + 2, skin),
        Some(HitTarget::EqOn),
        "the on button"
    );
    assert_eq!(
        equalizer_hit_test(layout.auto_button.x + 2, layout.auto_button.y + 2, skin),
        Some(HitTarget::EqAuto),
        "the auto button"
    );
}

#[test]
fn the_analyser_clamps_the_bands_to_the_classics_rows() {
    // The classic draws sixteen rows and clamps the band value to fifteen of
    // them, so a band that carries any signal reaches the top.
    assert!(
        (analyser_fraction(0.25) - 0.9375).abs() < 0.001,
        "a loud band"
    );
    assert!(analyser_fraction(1.0) <= 0.9375, "the loudest band");
    assert!(analyser_fraction(0.0).abs() < 0.001, "a silent band");
}

#[test]
fn the_bands_are_grouped_in_fours() {
    // The classic draws one bar per four bands, at the average of the four.
    let grouped = grouped_bands(&[0.0, 0.4, 0.8, 1.0, 0.0, 0.0, 0.0, 0.0]);

    assert_eq!(grouped.len(), 2);
    assert!(
        (grouped[0] - 0.55).abs() < 0.001,
        "the first bar: {grouped:?}"
    );
    assert!(grouped[1].abs() < 0.001, "the second bar: {grouped:?}");
}

#[test]
fn the_visualisation_draws_bands_within_its_area() {
    let skin = Skin::builtin();
    let mut model = UiModel::new(status(Duration::ZERO, Some(Duration::from_secs(1))));
    // The classic groups the bands in fours, so a bar is the average of four.
    model.bands = vec![0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0];

    let layout = visualization_layout(skin);
    let canvas = rendered_visualization(&model);
    let area = layout.area;
    let column_width = area.width / 3;

    let heights: Vec<usize> = (0..3)
        .map(|index| {
            let x = area.x + index * column_width + column_width / 2;
            (area.y..area.bottom())
                .filter(|&y| {
                    canvas
                        .pixel(u32::try_from(x).expect("x"), u32::try_from(y).expect("y"))
                        .is_some_and(|pixel| pixel == skin.visualizer_bar)
                })
                .count()
        })
        .collect();

    assert_eq!(heights[0], 0, "zero level draws no bars");
    assert!(heights[1] > 0, "half level draws a bar");
    // The classic clamps the band value to fifteen of its sixteen rows, so a
    // half level and a full one are both at the top.
    assert_eq!(heights[1], heights[2], "the bands are clamped alike");
    assert!(
        heights[1] * 2 > usize::try_from(area.height).unwrap_or(0),
        "a loud band fills most of the analyser"
    );

    for y in 0..i32::try_from(canvas.height()).expect("height") {
        for x in 0..i32::try_from(canvas.width()).expect("width") {
            if !area.contains(x, y) {
                let pixel =
                    canvas.pixel(u32::try_from(x).expect("x"), u32::try_from(y).expect("y"));
                assert_ne!(
                    pixel,
                    Some(skin.visualizer_bar),
                    "visualisation colour escaped the area at ({x}, {y})"
                );
            }
        }
    }
}

#[test]
fn the_visualisation_draws_a_vis_plugin_buffer_into_its_area() {
    let skin = Skin::builtin();
    let model = UiModel::new(status(Duration::ZERO, Some(Duration::from_secs(1))));
    // A fully opaque red buffer, packed as a<<24 | b<<16 | g<<8 | r.
    let buffer = VisBuffer {
        width: 320,
        height: 200,
        pixels: vec![(255_u32 << 24) | 0xFF; 320 * 200],
    };
    let mut canvas = SoftwareCanvas::new(VIS_WINDOW_SIZE.0, VIS_WINDOW_SIZE.1);
    render_visualization(
        &mut canvas,
        &model,
        &ActiveSkin::builtin(),
        1,
        Some(&buffer),
        false,
    );
    let layout = visualization_layout(skin);
    let pixel = canvas
        .pixel(
            u32::try_from(layout.area.x).expect("x"),
            u32::try_from(layout.area.y).expect("y"),
        )
        .expect("pixel inside the window");
    assert_eq!(pixel, wa_ui::Color::rgb(255, 0, 0));
}

#[test]
fn visualization_hit_testing_is_split_between_title_and_area() {
    let skin = Skin::builtin();
    let layout = visualization_layout(skin);

    assert_eq!(
        visualization_hit_test(1, 1, skin),
        Some(HitTarget::TitleBar)
    );
    assert_eq!(
        visualization_hit_test(
            layout.area.x + layout.area.width / 2,
            layout.area.y + layout.area.height / 2,
            skin
        ),
        Some(HitTarget::Visualizer)
    );
}

#[test]
fn the_equalizer_renders_at_classic_size() {
    let mut model = UiModel::new(status(Duration::ZERO, Some(Duration::from_secs(1))));
    model.eq.enabled = true;
    model.eq.bands_db[4] = 6.0;

    let canvas = rendered_equalizer(&model);
    let layout = equalizer_layout(Skin::builtin());

    assert_eq!(canvas.width(), 275);
    assert_eq!(canvas.height(), 116);

    for rect in std::iter::once(layout.preamp).chain(layout.bands.iter().copied()) {
        let pixel = canvas
            .pixel(
                u32::try_from(rect.x + rect.width / 2).expect("x"),
                u32::try_from(rect.y + rect.height / 2).expect("y"),
            )
            .expect("pixel");
        assert_eq!(pixel.a, 255, "slider {rect:?} is not painted");
    }
}
