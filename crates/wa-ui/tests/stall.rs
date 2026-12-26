//! A stalled UI thread must not starve playback.
//!
//! The engine runs on its own thread and the output sink pulls independently, so
//! blocking the thread that drives the UI for half a second must not underrun the
//! device: the ring keeps the audio flowing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wa_audio::NullSink;
use wa_core::{PlaybackState, PlayerCommand, PlayerEvent, StreamFormat};
use wa_dsp::GainStageHandle;
use wa_player::PlayerEventKind;
use wa_player::{Player, PlayerRequest, ReplayGainSettings, SymphoniaOpener};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn a_stalled_ui_thread_does_not_starve_playback() {
    let output = StreamFormat::new(48_000, 2).expect("valid format");
    let player = Player::start(
        Box::new(NullSink::realtime()),
        output,
        Arc::new(SymphoniaOpener),
        ReplayGainSettings {
            enabled: false,
            album: false,
            preamp_db: 0.0,
        },
        GainStageHandle::new(),
        1.0,
        0,
    )
    .expect("start player");
    player
        .send(PlayerRequest::AddTracks {
            paths: vec![fixture("chirp_44100_stereo.wav")],
        })
        .expect("add");
    player.command(PlayerCommand::Play).expect("play");

    wait_until("playback to start", || {
        player.status().state == PlaybackState::Playing
    });
    wait_until("playback to advance", || {
        player.status().position > Duration::ZERO
    });
    let before = player.status().position;

    // Stall the UI thread for half a second without draining a single event.
    std::thread::sleep(Duration::from_millis(500));

    let mut underruns = 0;
    while let Ok(event) = player.events().try_recv() {
        if let PlayerEventKind::Core(PlayerEvent::Underrun { .. }) = event {
            underruns += 1;
        }
    }
    assert_eq!(underruns, 0, "a stalled UI thread must not cause underruns");
    assert!(
        player.status().position > before,
        "playback did not advance during the stall"
    );
    player.shutdown().expect("shutdown");
}
