//! End-to-end tests for the player core, driven through a realtime null sink.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use wa_audio::NullSink;
use wa_core::{AudioProcessor, PlaybackState, PlayerCommand, PlayerEvent, StreamFormat, Volume};
use wa_dsp::GainStageHandle;
use wa_player::{
    Player, PlayerEventKind, PlayerRequest, RepeatMode, ReplayGainSettings, SymphoniaOpener,
};

const TIMEOUT: Duration = Duration::from_secs(15);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

fn player() -> Player {
    let output = StreamFormat::new(48_000, 2).expect("valid format");
    Player::start(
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
    .expect("start player")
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
fn set_speed_keeps_playback_running_and_position_advances() {
    let player = player();
    add_and_play(&player, &[fixture("chirp_44100_stereo.wav")]);

    wait_until("playback to start", || {
        player.status().state == PlaybackState::Playing
    });
    let before = player.status().position;
    player.set_speed(2.0).expect("set speed");

    // The re-opened session keeps playing; the reported position moves on.
    wait_until("position to advance after set_speed", || {
        player.status().position > before
    });
    assert_eq!(player.status().state, PlaybackState::Playing);

    // Out-of-range speeds are rejected at the API boundary.
    assert!(player.set_speed(0.4).is_err());
    assert!(player.set_speed(2.1).is_err());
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

fn wait_for_starts(player: &Player, count: usize) {
    let deadline = Instant::now() + TIMEOUT;
    let mut seen = 0;
    while Instant::now() < deadline && seen < count {
        if let Ok(event) = player.events().recv_timeout(Duration::from_millis(50))
            && matches!(
                event,
                PlayerEventKind::Core(PlayerEvent::TrackStarted { .. })
            )
        {
            seen += 1;
        }
    }
    assert!(seen >= count, "expected {count} track starts, saw {seen}");
}

#[test]
fn queued_tracks_play_before_the_rest_of_the_playlist() {
    let player = player();
    let queued = fixture("tone_48000_mono.wav");

    player
        .send(PlayerRequest::AddTracks {
            paths: vec![fixture("chirp_44100_stereo.wav")],
        })
        .expect("add");
    player
        .send(PlayerRequest::Enqueue {
            path: queued.clone(),
        })
        .expect("enqueue");
    wait_for_event(&player, |event| {
        matches!(event, PlayerEventKind::QueueChanged { length: 1 })
    });
    assert_eq!(player.status().queue_length, 1);

    player.command(PlayerCommand::Play).expect("play");

    wait_until("the queued track to play", || {
        player.status().track_path.as_deref() == Some(queued.as_path())
    });
    assert_eq!(player.status().queue_length, 0);
    assert_eq!(
        player.status().current_index,
        None,
        "a queued track is not a playlist entry"
    );

    wait_until("playback to finish", || {
        player.status().state == PlaybackState::Stopped
    });
    player.shutdown().expect("shutdown");
}

#[test]
fn the_queue_can_be_cleared() {
    let player = player();

    player
        .send(PlayerRequest::Enqueue {
            path: fixture("tone_48000_mono.wav"),
        })
        .expect("enqueue");
    player
        .send(PlayerRequest::Enqueue {
            path: fixture("chirp_44100_stereo.wav"),
        })
        .expect("enqueue");
    wait_until("two queued tracks", || player.status().queue_length == 2);

    player.send(PlayerRequest::ClearQueue).expect("clear");

    wait_for_event(&player, |event| {
        matches!(event, PlayerEventKind::QueueChanged { length: 0 })
    });
    // The event is published before the status snapshot, so wait for the snapshot.
    wait_until("the queue to empty", || player.status().queue_length == 0);

    player.shutdown().expect("shutdown");
}

#[test]
fn repeat_one_replays_the_same_track() {
    let player = player();
    add_and_play(&player, &[fixture("chirp_44100_stereo.wav")]);
    player
        .send(PlayerRequest::SetRepeat {
            mode: RepeatMode::One,
        })
        .expect("repeat");

    wait_for_starts(&player, 2);

    assert_eq!(player.status().repeat, RepeatMode::One);
    player.command(PlayerCommand::Stop).expect("stop");
    player.shutdown().expect("shutdown");
}

#[test]
fn repeat_all_wraps_around() {
    let player = player();
    player
        .send(PlayerRequest::AddTracks {
            paths: vec![fixture("chirp_44100_stereo.wav")],
        })
        .expect("add");
    player
        .send(PlayerRequest::SetRepeat {
            mode: RepeatMode::All,
        })
        .expect("repeat");
    player.command(PlayerCommand::Play).expect("play");

    wait_for_starts(&player, 2);

    assert_eq!(player.status().repeat, RepeatMode::All);
    player.command(PlayerCommand::Stop).expect("stop");
    player.shutdown().expect("shutdown");
}

#[test]
fn mode_changes_are_published() {
    let player = player();

    player
        .send(PlayerRequest::SetRepeat {
            mode: RepeatMode::All,
        })
        .expect("repeat");
    wait_for_event(&player, |event| {
        matches!(
            event,
            PlayerEventKind::ModeChanged {
                repeat: RepeatMode::All,
                shuffle: false
            }
        )
    });
    wait_until("the repeat mode to be published", || {
        player.status().repeat == RepeatMode::All
    });

    player
        .send(PlayerRequest::SetShuffle { enabled: true })
        .expect("shuffle");
    wait_until("shuffle to be published", || player.status().shuffle);

    player.shutdown().expect("shutdown");
}

#[test]
fn shuffle_still_advances_through_the_playlist() {
    let player = player();
    player
        .send(PlayerRequest::AddTracks {
            paths: vec![
                fixture("chirp_44100_stereo.wav"),
                fixture("tone_48000_mono.wav"),
            ],
        })
        .expect("add");
    player
        .send(PlayerRequest::SetShuffle { enabled: true })
        .expect("shuffle");
    player.command(PlayerCommand::Play).expect("play");
    wait_for_starts(&player, 1);

    player.command(PlayerCommand::Next).expect("next");
    wait_for_starts(&player, 2);

    let status = player.status();
    assert!(
        status.current_index.is_some(),
        "shuffle must still play playlist entries"
    );

    player.command(PlayerCommand::Stop).expect("stop");
    player.shutdown().expect("shutdown");
}

/// Processor that only counts the frames it is given.
struct CountingProcessor {
    frames: Arc<AtomicU64>,
}

impl AudioProcessor for CountingProcessor {
    fn process(&mut self, samples: &mut [f32], format: StreamFormat) {
        let channels = usize::from(format.channels());
        self.frames
            .fetch_add((samples.len() / channels) as u64, Ordering::Relaxed);
    }

    fn reset(&mut self) {}
}

#[test]
fn processor_and_visualization_requests_reach_the_engine() {
    let player = player();
    let frames = Arc::new(AtomicU64::new(0));

    player
        .set_processor(Some(Box::new(CountingProcessor {
            frames: Arc::clone(&frames),
        })))
        .expect("install processor");

    let mut tap = player
        .visualization_consumer()
        .expect("a visualisation tap");
    assert!(
        player.visualization_consumer().is_none(),
        "the tap can only be taken once"
    );

    add_and_play(&player, &[fixture("chirp_44100_stereo.wav")]);
    wait_until("the processor to see audio", || {
        frames.load(Ordering::Relaxed) > 0
    });

    let mut drained = Vec::new();
    let mut scratch = [0.0_f32; 4_096];
    loop {
        let count = tap.pop(&mut scratch);
        if count == 0 {
            break;
        }
        drained.extend_from_slice(&scratch[..count]);
    }

    assert!(!drained.is_empty(), "the tap produced no samples");
    assert!(
        drained.iter().all(|sample| sample.is_finite()),
        "the tap produced a non-finite sample"
    );

    player.command(PlayerCommand::Stop).expect("stop");
    player.shutdown().expect("shutdown");
}

#[test]
fn an_event_never_precedes_the_status_it_describes() {
    let player = player();
    add_and_play(&player, &[fixture("chirp_44100_stereo.wav")]);

    player.command(PlayerCommand::Pause).expect("pause");
    wait_for_event(&player, |event| {
        matches!(
            event,
            PlayerEventKind::Core(PlayerEvent::StateChanged {
                state: PlaybackState::Paused
            })
        )
    });

    assert_eq!(
        player.status().state,
        PlaybackState::Paused,
        "the snapshot must already reflect the event that announced it"
    );

    player.command(PlayerCommand::Stop).expect("stop");
    player.shutdown().expect("shutdown");
}
