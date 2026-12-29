//! `UiApp`: player events in, user intents out.
//!
//! Every test drives a real player on a realtime null sink, so the assertions cover the
//! whole path from `UiAction` to the audio engine.

use std::ffi::c_void;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wa_audio::NullSink;
use wa_core::{Pan, PlaybackState, StreamFormat, Volume};
use wa_dsp::{EqualizerHandle, GainStageHandle, SpectrumFrame};
use wa_player::{Player, ReplayGainSettings, SymphoniaOpener};
use wa_plugin_api::{ABI_VERSION, HostServices, PluginHeader, Str, VisPlugin};
use wa_plugin_host::PluginVis;
use wa_ui::{FocusTarget, SkinLoadEvent, TimeMode, UiAction, UiApp, UiSettings, WindowKind};

const TIMEOUT: Duration = Duration::from_secs(15);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

/// Builds an application with the default settings, except that motion is
/// never reduced.
///
/// The tests must not inherit the host's "Reduce motion" setting: the macOS
/// runners have it on, and it freezes the visualiser bands.
fn app() -> UiApp {
    app_with(motion_settings(false))
}

/// Builds an application with `settings`.
fn app_with(settings: UiSettings) -> UiApp {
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
    let eq_handle = EqualizerHandle::new(settings.eq.clamped());
    UiApp::new(player, settings, eq_handle)
}

/// Sets the repeat mode to all, so the single queued track plays again
/// instead of the playlist ending while a test runs.
fn repeat_playlist(app: &mut UiApp) {
    app.handle_action(UiAction::CycleRepeat).expect("repeat");
}

/// The settings of an application that may or may not reduce motion.
fn motion_settings(reduced_motion: bool) -> UiSettings {
    UiSettings {
        reduced_motion,
        ..UiSettings::default()
    }
}

/// Builds a minimal classic skin zip with a red `main.bmp` and returns its
/// bytes.
fn classic_skin_bytes() -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer.start_file("main.bmp", options).unwrap();
        writer
            .write_all(&bmp24(275, 116, |_, _| (255, 0, 0)))
            .unwrap();
        writer.finish().unwrap();
    }
    buffer.into_inner()
}

/// A 24-bit bottom-up BMP of the given size; `pixel` maps (x, y) to (r, g, b)
/// in top-down coordinates.
fn bmp24(width: u32, height: u32, pixel: impl Fn(u32, u32) -> (u8, u8, u8)) -> Vec<u8> {
    let stride = (width as usize * 3).div_ceil(4) * 4;
    let mut data = Vec::new();
    for y in (0..height).rev() {
        for x in 0..width {
            let (r, g, b) = pixel(x, y);
            data.extend_from_slice(&[b, g, r]);
        }
        data.resize(data.len() + (stride - width as usize * 3), 0);
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&u32::try_from(54 + data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&i32::try_from(width).unwrap().to_le_bytes());
    out.extend_from_slice(&i32::try_from(height).unwrap().to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&data);
    out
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
fn focus_next_walks_the_widgets_in_layout_order_and_wraps() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    assert_eq!(app.model().focus, None, "the focus starts nowhere");

    app.handle_action(UiAction::FocusNext).expect("focus next");
    assert_eq!(app.model().focus, Some(FocusTarget::ALL[0]));

    for target in FocusTarget::ALL.iter().skip(1) {
        app.handle_action(UiAction::FocusNext).expect("focus next");
        assert_eq!(app.model().focus, Some(*target));
    }

    app.handle_action(UiAction::FocusNext).expect("focus next");
    assert_eq!(
        app.model().focus,
        Some(FocusTarget::ALL[0]),
        "the focus wraps around to the first widget"
    );
}

#[test]
fn focus_previous_walks_the_widgets_backwards() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();

    // From nowhere, the focus wraps around to the last widget.
    app.handle_action(UiAction::FocusPrevious)
        .expect("focus previous");
    assert_eq!(
        app.model().focus,
        Some(*FocusTarget::ALL.last().expect("at least one widget")),
        "the focus wraps around to the last widget"
    );

    // Forward from the last widget wraps around to the first one.
    app.handle_action(UiAction::FocusNext).expect("focus next");
    assert_eq!(app.model().focus, Some(FocusTarget::ALL[0]));

    // Back from the first widget wraps around to the last one.
    app.handle_action(UiAction::FocusPrevious)
        .expect("focus previous");
    assert_eq!(
        app.model().focus,
        Some(*FocusTarget::ALL.last().expect("widgets"))
    );
}

#[test]
fn activating_the_play_button_plays_the_track() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");

    app.handle_action(UiAction::FocusNext).expect("focus next");
    app.handle_action(UiAction::FocusNext).expect("focus next");
    assert_eq!(app.model().focus, Some(FocusTarget::Play));

    app.handle_action(UiAction::ActivateFocus)
        .expect("activate");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });
}

#[test]
fn activating_the_shuffle_toggle_toggles_shuffle() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();

    let shuffle = FocusTarget::ALL
        .iter()
        .position(|target| *target == FocusTarget::Shuffle)
        .expect("the shuffle toggle is focusable");
    for _ in 0..=shuffle {
        app.handle_action(UiAction::FocusNext).expect("focus next");
    }
    assert_eq!(app.model().focus, Some(FocusTarget::Shuffle));

    app.handle_action(UiAction::ActivateFocus)
        .expect("activate");
    wait_until("shuffle to turn on", || app.player_status().shuffle);
}

#[test]
fn activating_a_window_button_asks_the_host_to_open_the_window() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();

    let equalizer = FocusTarget::ALL
        .iter()
        .position(|target| *target == FocusTarget::Equalizer)
        .expect("the equalizer button is focusable");
    for _ in 0..=equalizer {
        app.handle_action(UiAction::FocusNext).expect("focus next");
    }
    assert_eq!(app.model().focus, Some(FocusTarget::Equalizer));

    assert_eq!(
        app.focus_activation(),
        Some(UiAction::ToggleWindow(WindowKind::Equalizer)),
        "the window buttons are the host's to open"
    );
    let error = app
        .handle_action(UiAction::ActivateFocus)
        .expect_err("the application cannot open a window");
    assert!(
        error.to_string().contains("equalizer"),
        "the hand-off must name the window: {error}"
    );
}

#[test]
fn opening_files_is_the_hosts_work() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    let error = app
        .handle_action(UiAction::OpenFiles)
        .expect_err("the application cannot open the file dialog");
    assert!(
        error.to_string().contains("file dialog"),
        "the hand-off must name the dialog: {error}"
    );
}

#[test]
fn the_marquee_scrolls_while_motion_is_allowed() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app_with(motion_settings(false));
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    app.handle_action(UiAction::Play).expect("play");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });

    app.tick(Duration::from_millis(500));
    assert!(
        app.model().title_scroll > 0,
        "the marquee advances while the track plays"
    );

    wait_until("the bands to move", || {
        app.poll_visualization();
        app.model().bands.iter().any(|level| *level > 0.0)
    });
}

#[test]
fn reduced_motion_freezes_the_marquee_and_the_bands() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app_with(motion_settings(true));
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    app.handle_action(UiAction::Play).expect("play");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });

    app.tick(Duration::from_millis(500));
    assert_eq!(app.model().title_scroll, 0, "the marquee does not scroll");

    for _ in 0..10 {
        app.poll_visualization();
    }
    assert!(
        app.model().bands.iter().all(|level| *level == 0.0),
        "the visualiser bands stay still"
    );
}

/// Polls the visualisation until a band rises.
///
/// The failure message carries the playback state and the highest band, so a
/// timeout says what the application was doing.
fn wait_for_bands(app: &mut UiApp) {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        app.drain_events();
        app.poll_visualization();
        if app.model().bands.iter().any(|level| *level > 0.0) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "timed out waiting for the bands to rise: state={:?} max_band={:?} reduced_motion={}",
        app.player_status().state,
        app.model().bands.iter().copied().fold(0.0_f32, f32::max),
        wa_ui::reduced_motion(),
    );
}

/// Every test in this file drives a real player with its own decode thread;
/// run them one at a time so the decode threads are not starved on a loaded
/// runner.
static APP_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn stopping_zeroes_the_spectrum_bands() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    repeat_playlist(&mut app);
    app.handle_action(UiAction::Play).expect("play");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });
    wait_for_bands(&mut app);

    app.handle_action(UiAction::Stop).expect("stop");
    wait_until("playback to stop", || {
        app.player_status().state == PlaybackState::Stopped
    });
    app.drain_events();
    app.poll_visualization();
    assert!(
        app.model().bands.iter().all(|level| *level == 0.0),
        "stopping zeroes the bands: {:?}",
        app.model().bands
    );
}

#[test]
fn pausing_freezes_the_spectrum_bands() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    app.handle_action(UiAction::AddPaths(vec![fixture("chirp_44100_stereo.wav")]))
        .expect("add");
    repeat_playlist(&mut app);
    app.handle_action(UiAction::Play).expect("play");
    wait_until("playback to start", || {
        app.player_status().state == PlaybackState::Playing
    });
    wait_for_bands(&mut app);
    let frozen = app.model().bands.clone();

    app.handle_action(UiAction::Pause).expect("pause");
    wait_until("playback to pause", || {
        app.player_status().state == PlaybackState::Paused
    });
    app.drain_events();
    app.poll_visualization();
    assert_eq!(
        app.model().bands,
        frozen,
        "pausing freezes the bands where they are"
    );
}

#[test]
fn transport_actions_reach_the_player() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
fn setting_the_time_mode_switches_the_clock() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();

    app.handle_action(UiAction::SetTimeMode(TimeMode::Remaining))
        .expect("set remaining");
    assert_eq!(app.model().time_mode, TimeMode::Remaining);

    app.handle_action(UiAction::SetTimeMode(TimeMode::Elapsed))
        .expect("set elapsed");
    assert_eq!(app.model().time_mode, TimeMode::Elapsed);
}

#[test]
fn visualization_polling_fills_the_bands() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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

#[test]
fn requested_skin_load_swaps_the_active_skin() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    let dir = std::env::temp_dir().join(format!("winamp-rs-skin-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.wsz");
    std::fs::write(&path, classic_skin_bytes()).unwrap();

    app.request_skin_load(path.clone());
    wait_until("skin load to complete", || {
        !app.poll_skin_loads().is_empty()
    });
    let skin = app.active_skin();
    assert!(skin.classic().is_some(), "classic skin should be active");
    assert!(skin.sprite("main.bmp").is_some());

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_concurrent_skin_loads_both_deliver_last_wins() {
    fn skin_bytes(colour: (u8, u8, u8)) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            let options: zip::write::FileOptions<'_, '_, ()> = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("main.bmp", options).unwrap();
            writer.write_all(&bmp24(275, 116, |_, _| colour)).unwrap();
            writer.finish().unwrap();
        }
        buffer.into_inner()
    }

    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    let dir = std::env::temp_dir().join(format!("winamp-rs-skin-test-two-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("first.wsz");
    let second = dir.join("second.wsz");
    std::fs::write(&first, skin_bytes((255, 0, 0))).unwrap();
    std::fs::write(&second, skin_bytes((0, 255, 0))).unwrap();

    app.request_skin_load(first.clone());
    app.request_skin_load(second.clone());
    let mut events = Vec::new();
    wait_until("both skin loads to complete", || {
        events.extend(app.poll_skin_loads());
        events.len() == 2
    });
    // Both loads deliver, in completion order (worker threads race).
    let delivered: Vec<&PathBuf> = events
        .iter()
        .filter_map(|event| match event {
            SkinLoadEvent::Loaded { path } => Some(path),
            SkinLoadEvent::Failed { .. } => None,
        })
        .collect();
    assert_eq!(delivered.len(), 2);
    assert!(delivered.contains(&&first));
    assert!(delivered.contains(&&second));
    // The last delivered load wins: the active main.bmp matches the last
    // event's skin (first is red, second is green).
    let last = events.last().expect("at least one event");
    let expected = match last {
        SkinLoadEvent::Loaded { path } if path == &first => wa_ui::Color::rgb(255, 0, 0),
        SkinLoadEvent::Loaded { path } if path == &second => wa_ui::Color::rgb(0, 255, 0),
        other => panic!("unexpected last event: {other:?}"),
    };
    let sprite = app
        .active_skin()
        .sprite("main.bmp")
        .expect("active skin has main.bmp");
    assert_eq!(sprite.pixel(0, 0), Some(expected));

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failed_skin_load_keeps_the_current_skin() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();
    let before = app.active_skin();
    app.request_skin_load(PathBuf::from("/nonexistent/skin.wsz"));
    let mut events = Vec::new();
    wait_until("skin load failure to surface", || {
        events = app.poll_skin_loads();
        !events.is_empty()
    });
    assert_eq!(events.len(), 1);
    assert!(matches!(
        &events[0],
        SkinLoadEvent::Failed { path, .. } if path == &PathBuf::from("/nonexistent/skin.wsz")
    ));
    assert_eq!(app.active_skin().sprite("main.bmp"), None);
    assert!(std::ptr::eq(before.as_ref(), app.active_skin().as_ref()));
}

extern "C" fn fake_vis_create(_services: *const HostServices) -> *mut c_void {
    std::ptr::dangling_mut::<c_void>()
}

#[allow(unsafe_code)]
extern "C" fn fake_vis_render(
    _instance: *mut c_void,
    spectrum: *const f32,
    _waveform: *const f32,
    services: *const HostServices,
) {
    // Draw a distinctive rectangle over a cleared buffer.
    let services = unsafe { &*services };
    if let Some(clear) = services.clear {
        clear(0, 0, 0, 255);
    }
    if let Some(draw_rect) = services.draw_rect {
        draw_rect(10, 20, 30, 40, 200, 100, 50, 255);
    }
    // Read one spectrum value so the argument is genuinely used.
    let _ = unsafe { *spectrum };
}

extern "C" fn fake_vis_destroy(_instance: *mut c_void) {}

fn fake_vis_table() -> VisPlugin {
    VisPlugin {
        header: PluginHeader {
            abi_version: ABI_VERSION,
            struct_size: u32::try_from(std::mem::size_of::<VisPlugin>()).expect("size fits"),
            id: Str {
                ptr: b"fake_vis".as_ptr(),
                len: 8,
            },
            name: Str {
                ptr: b"Fake vis".as_ptr(),
                len: 8,
            },
            description: Str {
                ptr: b"Fake".as_ptr(),
                len: 4,
            },
        },
        create: Some(fake_vis_create),
        render: Some(fake_vis_render),
        destroy: Some(fake_vis_destroy),
    }
}

#[test]
fn vis_plugin_renders_into_the_host_buffer() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let app = app();
    let table = fake_vis_table();
    let plugin = PluginVis::new(&table).expect("fake vis plugin creates");
    app.set_vis_plugin(plugin);
    let frame = SpectrumFrame {
        spectrum: [[-90.0; 576]; 2],
        waveform: [[0.0; 576]; 2],
    };
    let buffer = app
        .render_vis_plugin(&frame)
        .expect("plugin renders a buffer");
    assert_eq!(buffer.width, 320);
    assert_eq!(buffer.height, 200);
    // The cleared background is opaque black.
    assert_eq!(buffer.pixels[0], 0xFF00_0000);
    // The drawn rectangle (a=255, b=50, g=100, r=200) covers (10, 20).
    let packed = (255_u32 << 24) | (50_u32 << 16) | (100_u32 << 8) | 0xC8_u32;
    assert_eq!(buffer.pixels[20 * 320 + 10], packed);
}

#[test]
fn without_a_vis_plugin_the_render_returns_none() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let app = app();
    let frame = SpectrumFrame {
        spectrum: [[-90.0; 576]; 2],
        waveform: [[0.0; 576]; 2],
    };
    assert!(app.render_vis_plugin(&frame).is_none());
}
