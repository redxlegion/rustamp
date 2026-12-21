//! `UiApp`: player events in, user intents out.
//!
//! Every test drives a real player on a realtime null sink, so the assertions cover the
//! whole path from `UiAction` to the audio engine.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use wa_audio::NullSink;
use wa_core::{Pan, PlaybackState, StreamFormat, Volume};
use wa_player::Player;
use wa_ui::{UiAction, UiApp, UiSettings};

const TIMEOUT: Duration = Duration::from_secs(15);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

fn app() -> UiApp {
    let output = StreamFormat::new(48_000, 2).expect("valid format");
    let player = Player::start(Box::new(NullSink::realtime()), output).expect("start player");
    UiApp::new(player, UiSettings::default()).expect("create app")
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn transport_actions_reach_the_player() {
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    app.handle_action(UiAction::Play).expect("play");

    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });

    app.handle_action(UiAction::Stop).expect("stop");
    wait_until("playback to stop", || {
        app.player_status().state == PlaybackState::Stopped
    });
}

#[test]
fn seek_actions_move_the_position() {
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    app.handle_action(UiAction::Play).expect("play");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });

    app.handle_action(UiAction::Seek(0.5)).expect("seek");
    wait_until("the position to reach the middle of the track", || {
        app.player_status().position >= Duration::from_millis(450)
    });
}

#[test]
fn playlist_actions_update_the_model() {
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![
        fixture("chirp_44100_stereo.wav"),
        fixture("tone_48000_mono.wav"),
    ]))
    .expect("add");

    wait_until("both rows to appear", || app.model().playlist.len() == 2);
    wait_until("the player to see both rows", || {
        app.player_status().playlist_length == 2
    });

    app.handle_action(UiAction::RemoveIndex(0)).expect("remove");
    wait_until("one row to remain", || app.model().playlist.len() == 1);
    wait_until("the player to see one row", || {
        app.player_status().playlist_length == 1
    });
}

#[test]
fn player_events_update_the_model() {
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    app.handle_action(UiAction::Play).expect("play");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });

    // The fixture is one second long; once it ends the player stops and the model
    // must report no current track.
    wait_until("the track to end", || {
        app.player_status().state == PlaybackState::Stopped
    });
    app.drain_events();
    assert_eq!(app.model().status.state, PlaybackState::Stopped);
    assert_eq!(app.model().status.track, None);
}

#[test]
fn equalizer_actions_update_the_shared_handle() {
    let mut app = app();
    app.handle_action(UiAction::SetEqBand(4, 6.0))
        .expect("set band");
    assert_eq!(app.equalizer_handle().settings().bands_db[4], 6.0);
    assert!(app.equalizer_handle().settings().enabled);

    app.handle_action(UiAction::ToggleEq).expect("toggle");
    assert!(!app.equalizer_handle().settings().enabled);
}

#[test]
fn volume_and_pan_actions_clamp_and_reach_the_player() {
    let mut app = app();
    app.handle_action(UiAction::SetVolume(2.0)).expect("volume");
    wait_until("volume to clamp to unity", || {
        app.player_status().volume == Volume::UNITY
    });

    app.handle_action(UiAction::SetPan(-3.0)).expect("pan");
    wait_until("pan to clamp to full left", || {
        app.player_status().pan == Pan::new(-1.0)
    });
}

#[test]
fn shuffle_and_repeat_actions_cycle_the_player_modes() {
    let mut app = app();

    app.handle_action(UiAction::ToggleShuffle).expect("shuffle");
    wait_until("shuffle to turn on", || app.player_status().shuffle);
    app.handle_action(UiAction::ToggleShuffle).expect("shuffle");
    wait_until("shuffle to turn off", || !app.player_status().shuffle);

    app.handle_action(UiAction::CycleRepeat).expect("repeat");
    wait_until("repeat to become all", || {
        app.player_status().repeat == wa_player::RepeatMode::All
    });
    app.handle_action(UiAction::CycleRepeat).expect("repeat");
    wait_until("repeat to become one", || {
        app.player_status().repeat == wa_player::RepeatMode::One
    });
    app.handle_action(UiAction::CycleRepeat).expect("repeat");
    wait_until("repeat to become off", || {
        app.player_status().repeat == wa_player::RepeatMode::Off
    });
}

#[test]
fn visualization_polling_fills_the_bands() {
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    app.handle_action(UiAction::Play).expect("play");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });

    wait_until("the tap to deliver samples", || {
        app.poll_visualization();
        !app.model().bands.is_empty()
    });
    assert!(
        app.model()
            .bands
            .iter()
            .all(|level| (0.0..=1.0).contains(level)),
        "band levels must stay in 0.0..=1.0"
    );
}
