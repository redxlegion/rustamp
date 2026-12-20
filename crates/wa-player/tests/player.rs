//! End-to-end tests for the player core, driven through a realtime null sink.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wa_audio::NullSink;
use wa_core::{PlaybackState, PlayerCommand, PlayerEvent, StreamFormat, Volume};
use wa_player::{Player, PlayerEventKind, PlayerRequest, RepeatMode};

const TIMEOUT: Duration = Duration::from_secs(15);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

fn player() -> Player {
    let output = StreamFormat::new(48_000, 2).expect("valid format");
    Player::start(Box::new(NullSink::realtime()), output).expect("start player")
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

fn wait_for_event(
    player: &Player,
    predicate: impl Fn(&PlayerEventKind) -> bool,
) -> PlayerEventKind {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(event) = player.events().recv_timeout(Duration::from_millis(50))
            && predicate(&event)
        {
            return event;
        }
    }
    panic!("timed out waiting for an event");
}

fn add_and_play(player: &Player, paths: &[PathBuf]) {
    player
        .send(PlayerRequest::AddTracks {
            paths: paths.to_vec(),
        })
        .expect("add tracks");
    player.command(PlayerCommand::Play).expect("play");
}

#[test]
fn player_plays_a_track_and_reports_progress() {
    let player = player();
    add_and_play(&player, &[fixture("chirp_44100_stereo.wav")]);

    wait_for_event(&player, |event| {
        matches!(
            event,
            PlayerEventKind::Core(PlayerEvent::TrackStarted { .. })
        )
    });
    wait_until("the position to advance", || {
        player.status().position > Duration::from_millis(100)
    });

    let status = player.status();
    assert_eq!(status.state, PlaybackState::Playing);
    assert_eq!(
        status.track_path.as_deref(),
        Some(fixture("chirp_44100_stereo.wav").as_path())
    );
    assert_eq!(status.playlist_length, 1);
    assert!(status.duration.is_some(), "duration must be known");
    assert!(status.output_description.contains("null sink"));

    player.shutdown().expect("shutdown");
}

#[test]
fn player_pauses_and_resumes() {
    let player = player();
    add_and_play(&player, &[fixture("chirp_44100_stereo.wav")]);
    wait_until("playback to start", || {
        player.status().position > Duration::from_millis(100)
    });

    player.command(PlayerCommand::Pause).expect("pause");
    wait_for_event(&player, |event| {
        matches!(
            event,
            PlayerEventKind::Core(PlayerEvent::StateChanged {
                state: PlaybackState::Paused
            })
        )
    });

    let paused = player.status();
    assert_eq!(paused.state, PlaybackState::Paused);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        player.status().position,
        paused.position,
        "a paused player must not advance"
    );

    player.command(PlayerCommand::Play).expect("resume");
    wait_until("playback to resume", || {
        player.status().position > paused.position
    });

    player.shutdown().expect("shutdown");
}

#[test]
fn player_moves_to_the_next_track_and_stops_at_the_end() {
    let player = player();
    add_and_play(
        &player,
        &[
            fixture("chirp_44100_stereo.wav"),
            fixture("tone_48000_mono.wav"),
        ],
    );

    let mut started = 0;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline && started < 2 {
        if let Ok(PlayerEventKind::Core(PlayerEvent::TrackStarted { .. })) =
            player.events().recv_timeout(Duration::from_millis(50))
        {
            started += 1;
        }
    }
    assert_eq!(started, 2, "both tracks must start");

    wait_until("playback to finish", || {
        player.status().state == PlaybackState::Stopped
    });

    player.shutdown().expect("shutdown");
}

#[test]
fn player_reports_unreadable_tracks() {
    let player = player();
    add_and_play(&player, &[PathBuf::from("/definitely/not/here.flac")]);

    let event = wait_for_event(&player, |event| {
        matches!(event, PlayerEventKind::Core(PlayerEvent::Error { .. }))
    });

    assert!(
        matches!(&event, PlayerEventKind::Core(PlayerEvent::Error { message }) if message.contains("here.flac")),
        "unexpected event: {event:?}"
    );
    assert_eq!(player.status().state, PlaybackState::Stopped);

    player.shutdown().expect("shutdown");
}

#[test]
fn playlist_requests_update_the_status() {
    let player = player();

    player
        .send(PlayerRequest::AddTracks {
            paths: vec![
                fixture("chirp_44100_stereo.wav"),
                fixture("tone_48000_mono.wav"),
            ],
        })
        .expect("add");
    wait_for_event(&player, |event| {
        matches!(event, PlayerEventKind::PlaylistChanged { length: 2 })
    });
    assert_eq!(player.status().playlist_length, 2);

    player.send(PlayerRequest::ClearPlaylist).expect("clear");
    wait_for_event(&player, |event| {
        matches!(event, PlayerEventKind::PlaylistChanged { length: 0 })
    });
    assert_eq!(player.status().playlist_length, 0);

    player.shutdown().expect("shutdown");
}

#[test]
fn playlists_round_trip_through_a_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("playlist.m3u");

    let player = player();
    player
        .send(PlayerRequest::AddTracks {
            paths: vec![fixture("chirp_44100_stereo.wav")],
        })
        .expect("add");
    player
        .send(PlayerRequest::SavePlaylist { path: path.clone() })
        .expect("save");
    wait_until("the playlist file to exist", || path.exists());

    player
        .send(PlayerRequest::LoadPlaylist { path })
        .expect("load");
    wait_for_event(&player, |event| {
        matches!(event, PlayerEventKind::PlaylistChanged { length: 1 })
    });

    player.shutdown().expect("shutdown");
}

#[test]
fn volume_and_pan_commands_are_applied() {
    let player = player();

    player
        .command(PlayerCommand::SetVolume {
            volume: Volume::new(0.25),
        })
        .expect("volume");
    wait_for_event(&player, |event| {
        matches!(
            event,
            PlayerEventKind::Core(PlayerEvent::VolumeChanged { .. })
        )
    });
    assert_eq!(player.status().volume, Volume::new(0.25));

    player
        .command(PlayerCommand::SetPan {
            pan: wa_core::Pan::new(-0.5),
        })
        .expect("pan");
    wait_until("the pan to be published", || {
        player.status().pan == wa_core::Pan::new(-0.5)
    });

    player.shutdown().expect("shutdown");
}

#[test]
fn seeking_moves_the_position() {
    let player = player();
    add_and_play(&player, &[fixture("chirp_44100_stereo.wav")]);
    wait_until("playback to start", || {
        player.status().position > Duration::from_millis(50)
    });

    player
        .command(PlayerCommand::Seek {
            position: Duration::from_millis(600),
        })
        .expect("seek");

    wait_until("the seek to take effect", || {
        let position = player.status().position;
        position >= Duration::from_millis(550) && position <= Duration::from_millis(950)
    });

    player.shutdown().expect("shutdown");
}

#[test]
fn playing_an_empty_playlist_reports_an_error() {
    let player = player();
    player.command(PlayerCommand::Play).expect("play");

    let event = wait_for_event(&player, |event| {
        matches!(event, PlayerEventKind::Core(PlayerEvent::Error { .. }))
    });

    assert!(
        matches!(&event, PlayerEventKind::Core(PlayerEvent::Error { message }) if message.contains("playlist is empty")),
        "unexpected event: {event:?}"
    );

    player.shutdown().expect("shutdown");
}
