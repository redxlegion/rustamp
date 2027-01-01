//! Reference-image tests for the four classic windows.
//!
//! The model is fixed, so the rendered pixels must be identical every run. The reference
//! PNGs are committed; when one is missing the test writes it and fails, so a fresh
//! checkout generates them once and then compares.

use std::path::{Path, PathBuf};
use std::time::Duration;

use wa_core::{Pan, PlaybackState, StreamFormat, Volume};
use wa_player::{PlayerStatus, RepeatMode};
use wa_ui::{ActiveSkin, PlaylistRow, UiModel, render_snapshot};

/// Builds the model every reference image is drawn from.
fn fixed_model() -> UiModel {
    let mut model = UiModel::new(PlayerStatus {
        state: PlaybackState::Playing,
        position: Duration::from_secs(65),
        duration: Some(Duration::from_secs(180)),
        track: None,
        track_path: Some(PathBuf::from("/music/fixture.wav")),
        current_index: Some(0),
        playlist_length: 3,
        queue_length: 0,
        repeat: RepeatMode::All,
        shuffle: true,
        volume: Volume::new(0.8),
        pan: Pan::new(-0.25),
        output: StreamFormat::new(48_000, 2).expect("valid format"),
        output_description: "snapshot".to_owned(),
        track_rate: 44_100,
        bitrate: Some(320_000),
    });

    model.playlist = vec![
        PlaylistRow {
            index: 0,
            title: "First Track".to_owned(),
            length: Some(Duration::from_secs(180)),
            playing: true,
        },
        PlaylistRow {
            index: 1,
            title: "Second Track".to_owned(),
            length: Some(Duration::from_secs(120)),
            playing: false,
        },
        PlaylistRow {
            index: 2,
            title: "Third Track".to_owned(),
            length: Some(Duration::from_secs(90)),
            playing: false,
        },
    ];
    model.selected = vec![0];
    model.bands = (0..32).map(|i| ((i * 7 % 5) as f32) / 4.0).collect();
    model
}

fn reference_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/reference")
        .join(name)
}

fn decode_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("read PNG header");
    let width = reader.info().width;
    let height = reader.info().height;
    let mut frame = vec![0_u8; reader.output_buffer_size().expect("buffer size")];
    let info = reader.next_frame(&mut frame).expect("read frame");
    (width, height, frame[..info.buffer_size()].to_vec())
}

#[test]
fn windows_match_their_reference_images() {
    let bytes = render_snapshot(&fixed_model(), &ActiveSkin::builtin(), 1).expect("snapshot");
    let (width, height, pixels) = decode_png(&bytes);
    let path = reference_path("windows.png");

    if !path.exists() {
        std::fs::create_dir_all(path.parent().expect("reference directory"))
            .expect("create reference directory");
        std::fs::write(&path, &bytes).expect("write reference");
        panic!(
            "reference image generated at {}; re-run to compare",
            path.display()
        );
    }

    let expected = std::fs::read(&path).expect("read reference");
    let (expected_width, expected_height, expected_pixels) = decode_png(&expected);
    assert_eq!((width, height), (expected_width, expected_height));

    let mut different = 0_usize;
    let mut max_difference = 0_u8;
    for (actual, expected) in pixels.iter().zip(&expected_pixels) {
        let difference = actual.abs_diff(*expected);
        max_difference = max_difference.max(difference);
        if difference > 2 {
            different += 1;
        }
    }
    assert!(
        max_difference <= 2,
        "pixels moved by more than the tolerance: {max_difference}"
    );
    let tolerance = pixels.len() / 10_000;
    assert!(
        different <= tolerance,
        "{different} pixels differ, tolerance is {tolerance}"
    );
}
