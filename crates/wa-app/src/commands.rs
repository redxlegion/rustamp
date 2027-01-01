//! Command implementations.

use crate::cli::{
    BackendChoice, Cli, Command, ConfigAction, LibraryAction, PlaylistAction, PluginsAction,
    TagAction,
};
use crate::logging;
use anyhow::{Context, bail};
use crossbeam_channel::{RecvTimeoutError, Sender};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wa_audio::{NullSink, OutputSink};
use wa_codec::SeekMode;
use wa_core::time::format_mmss;
use wa_core::{Pan, PlaybackState, PlayerCommand, PlayerEvent, StreamFormat, Volume};
use wa_dsp::{
    DspChain, DspStage, Equalizer, EqualizerHandle, EqualizerSettings, GainStage, GainStageHandle,
};
use wa_metadata::Tags;
use wa_output_cpal::{CpalSink, DeviceSelector};
use wa_player::{
    Player, PlayerEventKind, PlayerRequest, PlayerStatus, RepeatMode, ReplayGainSettings,
};
use wa_playlist::Playlist;
use wa_plugin_host::{
    Category, PluginDecoderOpener, PluginDspStage, PluginHost, PluginOutputSink, PluginVis,
};
use wa_ui::gpu::BackendChoice as UiBackend;
use wa_ui::{
    HostOptions, PlaylistRow, UiAction, UiApp, UiModel, UiSettings, WindowKind, WindowPositions,
    host, render_snapshot,
};

/// Runs the command selected on the command line.
#[allow(clippy::too_many_lines)]
pub fn run(cli: &Cli) -> anyhow::Result<()> {
    let paths =
        wa_config::Paths::discover().context("failed to determine application directories")?;
    let config_path = cli.config.clone().unwrap_or_else(|| paths.config_file());

    let loaded = wa_config::load(&config_path).with_context(|| {
        format!(
            "failed to load configuration from {}",
            config_path.display()
        )
    })?;

    let config = loaded.file.config();
    // The interface writes the places of the windows back into the file, so
    // it needs its own copy of it.
    let mut file = loaded.file.clone();
    logging::init(
        cli.log_level.as_deref(),
        &config.logging.level,
        cli.log_json || config.logging.json,
    )?;

    for warning in &loaded.warnings {
        tracing::warn!(%warning, "configuration was adjusted");
    }

    match &cli.command {
        None => ui(
            &UiArgs {
                paths: &[],
                null: false,
                scale: None,
                snapshot: None,
                skin: None,
                backend: cli.backend,
            },
            &mut file,
            &config_path,
        )?,
        Some(Command::Version) => print_version(),
        Some(Command::Config { action }) => match action {
            ConfigAction::Path => println!("{}", config_path.display()),
            ConfigAction::Show => {
                let text = loaded
                    .file
                    .to_toml_string()
                    .context("failed to render configuration")?;
                print!("{text}");
            }
            ConfigAction::ImportWinamp { path, write } => {
                import_winamp(&config_path, &loaded, path, *write)?;
            }
        },
        Some(Command::Doctor) => doctor(&paths, &config_path, &loaded),
        Some(Command::Probe { path, seek }) => probe(path, *seek)?,
        Some(Command::Devices) => devices(config)?,
        Some(Command::Play {
            paths,
            null,
            device,
            volume,
            max_seconds,
            stdin,
        }) => play(
            PlayArgs {
                paths: paths.clone(),
                null: *null,
                device: device.clone(),
                volume: *volume,
                max_seconds: *max_seconds,
                stdin: *stdin,
            },
            config,
        )?,
        Some(Command::Playlist { action }) => match action {
            PlaylistAction::Show { path } => playlist_show(path)?,
            PlaylistAction::Create { output, paths } => playlist_create(output, paths)?,
        },
        Some(Command::Tag { action }) => match action {
            TagAction::Get { path } => tag_get(path)?,
            TagAction::Set {
                path,
                title,
                artist,
                album,
                album_artist,
                genre,
                year,
                track,
                track_total,
                disc,
                disc_total,
                comment,
                composer,
                isrc,
            } => tag_set(
                path,
                &Tags {
                    title: title.clone(),
                    artists: artist.clone(),
                    album: album.clone(),
                    album_artist: album_artist.clone(),
                    genres: genre.clone(),
                    year: *year,
                    track_number: *track,
                    track_total: *track_total,
                    disc_number: *disc,
                    disc_total: *disc_total,
                    comment: comment.clone(),
                    composer: composer.clone(),
                    isrc: isrc.clone(),
                    ..Tags::default()
                },
            )?,
        },
        Some(Command::Plugins { action }) => match action {
            PluginsAction::List => {
                plugins_list(config);
            }
        },
        Some(Command::Library { action }) => match action {
            LibraryAction::Scan { folders, db } => library_scan(&paths, folders, db.as_deref())?,
            LibraryAction::Search { query, db, limit } => {
                library_search(&paths, query, db.as_deref(), *limit)?;
            }
            LibraryAction::Stats { db } => library_stats(&paths, db.as_deref())?,
        },
        Some(Command::Ui {
            paths,
            null,
            scale,
            snapshot,
            skin,
        }) => ui(
            &UiArgs {
                paths,
                null: *null,
                scale: *scale,
                snapshot: snapshot.as_deref(),
                skin: skin.as_deref(),
                backend: cli.backend,
            },
            &mut file,
            &config_path,
        )?,
    }

    Ok(())
}

/// Prints the application name and version.
fn print_version() {
    println!("rustamp {}", env!("CARGO_PKG_VERSION"));
}

/// Prints environment, configuration and runtime status.
fn doctor(paths: &wa_config::Paths, config_path: &Path, loaded: &wa_config::Loaded) {
    let source = match loaded.source {
        wa_config::ConfigSource::Defaults => "defaults (no file yet)",
        wa_config::ConfigSource::File => "file",
        wa_config::ConfigSource::Recovered => "recovered (file was unusable)",
    };
    let config = loaded.file.config();
    let unknown = loaded.file.unknown_keys();

    println!("rustamp {}", env!("CARGO_PKG_VERSION"));
    println!("config file: {} ({source})", config_path.display());
    println!("config warnings: {}", loaded.warnings.len());
    println!("unknown config keys: {}", unknown.len());
    println!("data dir: {}", paths.data_dir().display());
    println!("cache dir: {}", paths.cache_dir().display());
    println!("log level: {}", config.logging.level);

    match wa_output_cpal::list_devices() {
        Ok(devices) => println!("audio output: {} device(s) available", devices.len()),
        Err(err) => println!("audio output: unavailable ({err})"),
    }
}

/// Decodes a file completely and reports what it contains.
fn probe(path: &Path, seek: Option<u64>) -> anyhow::Result<()> {
    let mut decoder =
        wa_codec::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let format = decoder.format();
    let info = decoder.info();
    let channels = usize::from(format.channels());

    println!("file: {}", path.display());
    println!("container: {}", info.container);
    println!("codec: {}", info.codec);
    println!("sample rate: {} Hz", format.sample_rate());
    println!("channels: {}", format.channels());
    println!(
        "frames: {}",
        format
            .frames()
            .map_or_else(|| "unknown".to_owned(), |frames| frames.to_string())
    );
    println!(
        "duration: {}",
        format
            .duration()
            .map_or_else(|| "unknown".to_owned(), format_mmss)
    );

    let mut chunk = vec![0.0_f32; channels * 4_096];
    let mut frames_decoded = 0_u64;
    let mut peak = 0.0_f32;
    loop {
        let frames = decoder
            .read(&mut chunk)
            .with_context(|| format!("cannot decode {}", path.display()))?;
        if frames == 0 {
            break;
        }
        frames_decoded += frames as u64;
        for sample in &chunk[..frames * channels] {
            peak = peak.max(sample.abs());
        }
    }

    println!("decoded frames: {frames_decoded}");
    println!("peak: {peak:.4}");

    if let Some(expected) = format.frames()
        && frames_decoded != expected
    {
        bail!("decoded {frames_decoded} frames but the container reports {expected}");
    }

    if let Some(target) = seek {
        let position = decoder
            .seek(target, SeekMode::Accurate)
            .with_context(|| format!("cannot seek in {}", path.display()))?;
        println!("seek to {target}: landed at {position}");
    }

    Ok(())
}

/// Discovers and loads the plugins under the data directory.
fn load_plugin_host(config: &wa_config::Config) -> PluginHost {
    let root = wa_config::Paths::discover().map_or_else(
        |_| PathBuf::from("plugins"),
        |paths| paths.data_dir().join("plugins"),
    );
    PluginHost::load_all(&root, &config.plugins)
}

/// Lists the available output devices and loaded plugin outputs.
fn devices(config: &wa_config::Config) -> anyhow::Result<()> {
    let host = load_plugin_host(config);
    let devices = wa_output_cpal::list_devices().context("cannot list audio devices")?;

    if devices.is_empty() && host.by_category(Category::Output).is_empty() {
        println!("no audio output devices are available");
        return Ok(());
    }

    for device in devices {
        let marker = if device.is_default { " (default)" } else { "" };
        println!("{}{marker}", device.id);
        println!("    {}", device.name);
    }

    for plugin in host.by_category(Category::Output) {
        println!("plugin:{}", plugin.id);
        println!("    {}", plugin.name);
    }

    Ok(())
}

/// Discovers and loads plugins, printing their category, id, name and
/// status.
fn plugins_list(config: &wa_config::Config) {
    let host = load_plugin_host(config);
    for plugin in host.plugins() {
        println!(
            "{} {} {} (loaded)",
            plugin.category.name(),
            plugin.id,
            plugin.name
        );
    }
    for skipped in host.skipped() {
        println!(
            "{} {} (skipped: {})",
            skipped.category.name(),
            skipped.file_stem,
            skipped.reason
        );
    }
    for error in host.errors() {
        println!(
            "{} {} (error: {})",
            error.category.name(),
            error.path.display(),
            error.error
        );
    }
}

/// Arguments of the `play` command.
struct PlayArgs {
    paths: Vec<PathBuf>,
    null: bool,
    device: Option<String>,
    volume: Option<f32>,
    max_seconds: Option<f64>,
    stdin: bool,
}

/// Plays files and prints what happens.
fn play(args: PlayArgs, config: &wa_config::Config) -> anyhow::Result<()> {
    let host = load_plugin_host(config);
    let (sink, output) = build_output(args.null, args.device.as_deref(), config, Some(&host))?;
    let gain = GainStageHandle::new();
    let mut stages: Vec<Box<dyn DspStage>> =
        vec![
            Box::new(GainStage::new(&gain, config.playback.replay_gain_preamp_db))
                as Box<dyn DspStage>,
        ];
    stages.extend(plugin_dsp_stages(&host));
    let chain = DspChain::new(stages);
    let player = Player::start(
        sink,
        output,
        Arc::new(PluginDecoderOpener::new(host)),
        replay_gain_settings(config),
        gain,
        config.playback.speed,
        config.playback.crossfade_ms,
    )
    .context("cannot start the player")?;
    player
        .set_processor(Some(Box::new(chain)))
        .context("cannot install the DSP chain")?;

    player
        .send(PlayerRequest::AddTracks { paths: args.paths })
        .context("cannot add tracks")?;

    if let Some(volume) = args.volume {
        player
            .command(PlayerCommand::SetVolume {
                volume: Volume::new(volume),
            })
            .context("cannot set the volume")?;
    }

    if args.stdin {
        spawn_stdin_reader(player.sender());
    }

    player
        .command(PlayerCommand::Play)
        .context("cannot start playback")?;

    let deadline = args
        .max_seconds
        .map(|seconds| Instant::now() + Duration::from_secs_f64(seconds.max(0.0)));
    let mut failure: Option<String> = None;

    loop {
        match player.events().recv_timeout(Duration::from_millis(100)) {
            Ok(PlayerEventKind::Core(event)) => {
                print_event(&event);
                match event {
                    PlayerEvent::Error { message } => failure = Some(message),
                    PlayerEvent::StateChanged {
                        state: PlaybackState::Stopped,
                    } => break,
                    _ => {}
                }
            }
            Ok(PlayerEventKind::PlaylistChanged { length }) => {
                println!("playlist: {length} track(s)");
            }
            Ok(PlayerEventKind::QueueChanged { length }) => {
                println!("queue: {length} track(s)");
            }
            Ok(PlayerEventKind::ModeChanged { repeat, shuffle }) => {
                println!("mode: repeat {repeat:?}, shuffle {shuffle}");
            }
            Ok(PlayerEventKind::Stopped) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        if let Some(deadline) = deadline
            && Instant::now() >= deadline
        {
            println!("time limit reached");
            break;
        }

        // Never wait forever: a failed start reports an error and stops the player, and an
        // event can be dropped if the queue is full.
        if failure.is_some() && player.status().state == PlaybackState::Stopped {
            break;
        }
    }

    player.shutdown().context("cannot stop the player")?;

    if let Some(message) = failure {
        bail!("playback failed: {message}");
    }

    Ok(())
}

/// Builds the output backend and the format the engine should produce.
///
/// When `plugins.output` names a loaded output plugin, the sink is a
/// [`PluginOutputSink`] at 44.1 kHz stereo; otherwise the built-in
/// cpal sink (or the null sink) is used.
fn build_output(
    null: bool,
    device: Option<&str>,
    config: &wa_config::Config,
    host: Option<&PluginHost>,
) -> anyhow::Result<(Box<dyn OutputSink>, StreamFormat)> {
    if let Some(host) = host
        && let Some(id) = &config.plugins.output
        && let Some(plugin) = host.find(Category::Output, id)
        && let Some(table) = plugin.table.as_output()
    {
        let output = StreamFormat::new(44_100, 2).context("invalid plugin output format")?;
        return Ok((Box::new(PluginOutputSink::new(table)), output));
    }
    if null {
        let output = StreamFormat::new(48_000, 2).context("invalid null output format")?;
        return Ok((Box::new(NullSink::realtime()), output));
    }

    let selector = device.map_or(DeviceSelector::Default, |id| {
        DeviceSelector::Id(id.to_owned())
    });
    let config = wa_output_cpal::preferred_config(&selector)
        .context("cannot determine the output format")?;
    let output = StreamFormat::new(config.sample_rate, config.channels)
        .context("the device reports an unusable format")?;

    Ok((Box::new(CpalSink::new(selector)), output))
}

/// Builds the DSP stages of every loaded DSP plugin, in discovery
/// order.
fn plugin_dsp_stages(host: &PluginHost) -> Vec<Box<dyn DspStage>> {
    let mut stages = Vec::new();
    for plugin in host.by_category(Category::Dsp) {
        if let Some(table) = plugin.table.as_dsp()
            && let Ok(stage) = PluginDspStage::new(table)
        {
            stages.push(Box::new(stage) as Box<dyn DspStage>);
        }
    }
    stages
}

/// The replay-gain settings of `config.playback`, for a player.
fn replay_gain_settings(config: &wa_config::Config) -> ReplayGainSettings {
    ReplayGainSettings {
        enabled: config.playback.replay_gain,
        album: config.playback.replay_gain_album,
        preamp_db: config.playback.replay_gain_preamp_db,
    }
}

/// The arguments of the interface command.
struct UiArgs<'a> {
    /// The files to open.
    paths: &'a [PathBuf],
    /// Whether the audio output is a null sink.
    null: bool,
    /// The interface scale factor, if the command line names one.
    scale: Option<u32>,
    /// Where a snapshot is written, if one is asked for.
    snapshot: Option<&'a Path>,
    /// The skin to load, if one is named.
    skin: Option<&'a Path>,
    /// The canvas backend to use.
    backend: Option<BackendChoice>,
}

/// Starts the desktop interface, or renders a snapshot when `--snapshot` is given.
///
/// # Errors
///
/// Returns an error when the input files cannot be opened, the player cannot start, or
/// the windows cannot be created.
fn ui(
    args: &UiArgs<'_>,
    file: &mut wa_config::ConfigFile,
    config_path: &Path,
) -> anyhow::Result<()> {
    let UiArgs {
        paths,
        null,
        scale,
        snapshot,
        skin,
        backend,
    } = *args;
    let backend = backend.unwrap_or_default();
    let config = file.config();
    let scale = scale.unwrap_or(config.ui.scale).max(1);

    let locale = config.ui.locale.clone().unwrap_or_else(|| "en".to_owned());
    let data_dir = wa_config::Paths::discover()
        .map(|paths| paths.data_dir().to_path_buf())
        .unwrap_or_default();
    wa_ui::strings::install(wa_ui::strings::Strings::load(&locale, &data_dir));

    if let Some(snapshot) = snapshot {
        let bytes = render_snapshot_from_files(paths, scale, skin)?;
        std::fs::write(snapshot, &bytes)
            .with_context(|| format!("cannot write snapshot to {}", snapshot.display()))?;
        println!("wrote {}", snapshot.display());
        return Ok(());
    }

    let host = load_plugin_host(config);
    let (sink, output) = build_output(null, None, config, Some(&host))?;
    let gain = GainStageHandle::new();
    let settings = UiSettings {
        scale,
        skin: config.ui.skin.clone(),
        always_on_top: config.ui.always_on_top,
        eq: EqualizerSettings::default(),
        reduced_motion: wa_ui::reduced_motion(),
    };
    let eq_handle = EqualizerHandle::new(settings.eq.clamped());
    let mut stages: Vec<Box<dyn DspStage>> =
        vec![
            Box::new(GainStage::new(&gain, config.playback.replay_gain_preamp_db))
                as Box<dyn DspStage>,
        ];
    stages.extend(plugin_dsp_stages(&host));
    stages.push(Box::new(Equalizer::new(&eq_handle)) as Box<dyn DspStage>);
    let chain = DspChain::new(stages);
    let mut vis_plugin = None;
    for plugin in host.by_category(Category::Vis) {
        if let Some(table) = plugin.table.as_vis()
            && let Ok(vis) = PluginVis::new(table)
        {
            vis_plugin = Some(vis);
            break;
        }
    }
    let player = Player::start(
        sink,
        output,
        Arc::new(PluginDecoderOpener::new(host)),
        replay_gain_settings(config),
        gain,
        config.playback.speed,
        config.playback.crossfade_ms,
    )
    .context("cannot start the player")?;
    player
        .set_processor(Some(Box::new(chain)))
        .context("cannot install the DSP chain")?;
    let always_on_top = settings.always_on_top;
    let mut app = UiApp::new(player, settings, eq_handle);
    if let Some(vis) = vis_plugin {
        app.set_vis_plugin(vis);
    }
    if !paths.is_empty() {
        app.handle_action(UiAction::AddPaths(paths.to_vec()))
            .context("cannot open the input files")?;
    }
    let host_skin = load_startup_skin(&mut app, skin);
    let skins_dir = wa_config::Paths::discover()
        .ok()
        .map(|paths| paths.data_dir().join("skins"));
    // The windows come back where they were the last time.
    let positions = window_positions_from_config(config);
    host::run(
        app,
        HostOptions {
            scale,
            backend: ui_backend(backend),
            always_on_top,
            skin: host_skin,
            skins_dir,
            window_positions: positions.clone(),
        },
    )
    .map_err(anyhow::Error::from)?;

    save_window_positions(&positions, file, config_path)?;
    Ok(())
}

/// The canvas backend the user asked for.
fn ui_backend(backend: BackendChoice) -> UiBackend {
    match backend {
        BackendChoice::Auto => UiBackend::Auto,
        BackendChoice::Gpu => UiBackend::Gpu,
        BackendChoice::Vulkan => UiBackend::Vulkan,
        BackendChoice::Gl => UiBackend::Gl,
        BackendChoice::Software => UiBackend::Software,
    }
}

/// Loads the skin the windows draw with.
///
/// A skin named on the command line wins; otherwise the skin built into the
/// application is used.
fn load_startup_skin(app: &mut UiApp, skin: Option<&Path>) -> Option<wa_ui::SkinSource> {
    let host_skin = skin.map(|path| wa_ui::SkinSource::Path(path.to_path_buf()));
    if host_skin.is_none() {
        match wa_skin::embedded_default() {
            Ok(skin) => app.set_active_skin(wa_ui::ActiveSkin::from_skin(skin)),
            Err(err) => {
                eprintln!(
                    "rustamp: embedded default skin failed to load ({err}); using the built-in skin"
                );
            }
        }
    }
    host_skin
}

/// The places of the windows the configuration remembers.
fn window_positions_from_config(config: &wa_config::Config) -> WindowPositions {
    let positions = WindowPositions::default();
    for placement in &config.ui.window_positions {
        if let Some(kind) = WindowKind::from_name(&placement.window) {
            positions.set(kind, placement.x, placement.y);
        }
    }
    positions
}

/// Writes the places of the windows back into the configuration file.
///
/// The file is only written when the places changed, so the configuration
/// keeps its time stamp when the windows did not move.
fn save_window_positions(
    positions: &WindowPositions,
    file: &mut wa_config::ConfigFile,
    config_path: &Path,
) -> anyhow::Result<()> {
    let places: Vec<wa_config::WindowPlacement> = positions
        .all()
        .into_iter()
        .map(|placement| wa_config::WindowPlacement {
            window: placement.kind.name().to_owned(),
            x: placement.x,
            y: placement.y,
        })
        .collect();
    if places == file.config().ui.window_positions {
        return Ok(());
    }
    file.config_mut().ui.window_positions = places;
    wa_config::save(config_path, file)
        .with_context(|| format!("cannot write {}", config_path.display()))?;
    Ok(())
}

/// Builds a deterministic model from the input files and renders all four windows.
fn render_snapshot_from_files(
    paths: &[PathBuf],
    scale: u32,
    skin: Option<&Path>,
) -> anyhow::Result<Vec<u8>> {
    let mut rows = Vec::new();
    let mut output = StreamFormat::new(48_000, 2).context("invalid snapshot output format")?;
    for path in paths {
        let decoder = wa_codec::open(path)?;
        let format = decoder.format();
        output = format;
        rows.push(PlaylistRow {
            index: rows.len(),
            title: path.file_name().map_or_else(
                || path.to_string_lossy().into_owned(),
                |name| name.to_string_lossy().into_owned(),
            ),
            length: format.duration(),
            playing: false,
        });
    }

    let mut model = UiModel::new(PlayerStatus {
        state: PlaybackState::Playing,
        position: Duration::ZERO,
        duration: rows.first().and_then(|row| row.length),
        track: None,
        track_path: paths.first().cloned(),
        current_index: if rows.is_empty() { None } else { Some(0) },
        playlist_length: rows.len(),
        queue_length: 0,
        repeat: RepeatMode::Off,
        shuffle: false,
        volume: Volume::UNITY,
        pan: Pan::CENTER,
        output,
        output_description: "snapshot".to_owned(),
        track_rate: output.sample_rate(),
        bitrate: None,
    });
    model.playlist = rows;
    model.selected = if model.playlist.is_empty() {
        Vec::new()
    } else {
        vec![0]
    };
    model.bands = (0..32).map(|i| ((i * 7 % 5) as f32) / 4.0).collect();

    let active = match skin {
        Some(path) => match wa_skin::load_file(path) {
            Ok(skin) => wa_ui::ActiveSkin::from_skin(skin),
            Err(err) => {
                eprintln!(
                    "rustamp: cannot load skin {} ({err}); rendering with the built-in skin",
                    path.display()
                );
                wa_ui::ActiveSkin::builtin()
            }
        },
        None => wa_ui::ActiveSkin::builtin(),
    };
    render_snapshot(&model, &active, scale).context("cannot render the snapshot")
}

/// What a line of standard input asks the player to do.
#[derive(Debug, Clone, PartialEq)]
enum ControlAction {
    /// Apply a transport command.
    Command(PlayerCommand),
    /// Stop the player.
    Quit,
    /// The line was not understood.
    Unknown,
}

/// Parses one line of standard input.
fn parse_control(line: &str) -> ControlAction {
    match line {
        "pause" => ControlAction::Command(PlayerCommand::Pause),
        "play" | "resume" => ControlAction::Command(PlayerCommand::Play),
        "stop" => ControlAction::Command(PlayerCommand::Stop),
        "next" => ControlAction::Command(PlayerCommand::Next),
        "prev" | "previous" => ControlAction::Command(PlayerCommand::Previous),
        "quit" | "exit" => ControlAction::Quit,
        other => match other
            .strip_prefix("seek ")
            .and_then(|seconds| seconds.trim().parse::<f64>().ok())
        {
            Some(seconds) => ControlAction::Command(PlayerCommand::Seek {
                position: Duration::from_secs_f64(seconds.max(0.0)),
            }),
            None => ControlAction::Unknown,
        },
    }
}

/// Reads transport commands from standard input and forwards them to the player.
fn spawn_stdin_reader(sender: Sender<PlayerRequest>) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else {
                return;
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }

            match parse_control(line) {
                ControlAction::Command(command) => {
                    if sender.send(PlayerRequest::Command(command)).is_err() {
                        return;
                    }
                }
                ControlAction::Quit => {
                    let _ = sender.send(PlayerRequest::Shutdown);
                    return;
                }
                ControlAction::Unknown => eprintln!("unknown command: {line}"),
            }
        }
    });
}

/// Prints a playback event.
fn print_event(event: &PlayerEvent) {
    match event {
        PlayerEvent::StateChanged { state } => println!("state: {state:?}"),
        PlayerEvent::TrackStarted { track } => println!("track started: {track}"),
        PlayerEvent::TrackEnded { track } => println!("track ended: {track}"),
        PlayerEvent::Position { position } => println!("position: {}", format_mmss(*position)),
        PlayerEvent::VolumeChanged { volume } => println!("volume: {:.2}", volume.get()),
        PlayerEvent::PanChanged { pan } => println!("pan: {:.2}", pan.get()),
        PlayerEvent::Underrun { frames } => println!("underrun: {frames} frame(s)"),
        PlayerEvent::DeviceLost { reason } => println!("device lost: {reason}"),
        PlayerEvent::DeviceRecovered { reason } => println!("device recovered: {reason}"),
        PlayerEvent::Error { message } => eprintln!("error: {message}"),
    }
}

/// Prints the tags of an audio file.
fn tag_get(path: &Path) -> anyhow::Result<()> {
    let tags = wa_metadata::read_tags(path)
        .with_context(|| format!("cannot read the tags of {}", path.display()))?;

    println!("file: {}", path.display());
    if let Some(title) = &tags.title {
        println!("title: {title}");
    }
    if !tags.artists.is_empty() {
        println!("artist: {}", tags.artists.join("; "));
    }
    if let Some(album) = &tags.album {
        println!("album: {album}");
    }
    if let Some(album_artist) = &tags.album_artist {
        println!("album artist: {album_artist}");
    }
    if !tags.genres.is_empty() {
        println!("genre: {}", tags.genres.join("; "));
    }
    if let Some(year) = tags.year {
        println!("year: {year}");
    }
    if let Some(track) = tags.track_number {
        println!("track: {track}");
    }
    if let Some(total) = tags.track_total {
        println!("track total: {total}");
    }
    if let Some(disc) = tags.disc_number {
        println!("disc: {disc}");
    }
    if let Some(total) = tags.disc_total {
        println!("disc total: {total}");
    }
    if let Some(comment) = &tags.comment {
        println!("comment: {comment}");
    }
    if let Some(composer) = &tags.composer {
        println!("composer: {composer}");
    }
    if let Some(isrc) = &tags.isrc {
        println!("isrc: {isrc}");
    }
    Ok(())
}

/// Writes tags into an audio file.
fn tag_set(path: &Path, tags: &Tags) -> anyhow::Result<()> {
    wa_metadata::write_tags(path, tags)
        .with_context(|| format!("cannot write the tags of {}", path.display()))?;
    println!("wrote the tags of {}", path.display());
    Ok(())
}

/// Prints the entries of a playlist file.
fn playlist_show(path: &Path) -> anyhow::Result<()> {
    let playlist = wa_playlist::load(path)
        .with_context(|| format!("cannot read playlist {}", path.display()))?;

    println!("{} track(s)", playlist.len());
    for (index, entry) in playlist.iter().enumerate() {
        let title = entry.title.as_deref().unwrap_or("-");
        let length = entry.length_ms.map_or_else(
            || "-".to_owned(),
            |ms| format_mmss(Duration::from_millis(ms)),
        );
        println!("{index}: {length} {title} {}", entry.path.display());
    }

    Ok(())
}

/// Writes a playlist file containing the given tracks.
fn playlist_create(output: &Path, paths: &[PathBuf]) -> anyhow::Result<()> {
    let mut playlist = Playlist::new();
    for path in paths {
        playlist.push(path);
    }

    wa_playlist::save(output, &playlist)
        .with_context(|| format!("cannot write playlist {}", output.display()))?;

    println!("wrote {} track(s) to {}", playlist.len(), output.display());
    Ok(())
}

/// Resolves the library database path.
fn library_path(paths: &wa_config::Paths, db: Option<&Path>) -> PathBuf {
    db.map_or_else(|| paths.library_db(), Path::to_path_buf)
}

/// Opens the library, creating the directory that holds it.
fn open_library(
    paths: &wa_config::Paths,
    db: Option<&Path>,
) -> anyhow::Result<wa_library::Library> {
    let path = library_path(paths, db);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    wa_library::Library::open(&path)
        .with_context(|| format!("cannot open library {}", path.display()))
}

/// Indexes folders into the library.
fn library_scan(
    paths: &wa_config::Paths,
    folders: &[PathBuf],
    db: Option<&Path>,
) -> anyhow::Result<()> {
    let mut library = open_library(paths, db)?;

    for folder in folders {
        library
            .add_folder(folder)
            .with_context(|| format!("cannot record {}", folder.display()))?;
        let report = library
            .index_folder(folder)
            .with_context(|| format!("cannot index {}", folder.display()))?;
        println!(
            "{}: scanned {}, added {}, updated {}, unchanged {}, removed {}, failed {}",
            folder.display(),
            report.scanned,
            report.added,
            report.updated,
            report.unchanged,
            report.removed,
            report.failed
        );
    }

    println!(
        "library: {} track(s) in {}",
        library.track_count().context("cannot count tracks")?,
        library_path(paths, db).display()
    );
    Ok(())
}

/// Searches the library and prints the matches.
fn library_search(
    paths: &wa_config::Paths,
    query: &str,
    db: Option<&Path>,
    limit: usize,
) -> anyhow::Result<()> {
    let library = open_library(paths, db)?;
    let results = library
        .search(query, limit)
        .with_context(|| format!("search for {query:?} failed"))?;

    println!("{} result(s)", results.len());
    for track in results {
        let title = track.title.as_deref().unwrap_or("-");
        let artist = track.artist.as_deref().unwrap_or("-");
        let album = track.album.as_deref().unwrap_or("-");
        println!("{title} — {artist} — {album} ({})", track.path.display());
    }
    Ok(())
}

/// Prints library statistics.
fn library_stats(paths: &wa_config::Paths, db: Option<&Path>) -> anyhow::Result<()> {
    let library = open_library(paths, db)?;

    println!("database: {}", library_path(paths, db).display());
    println!(
        "schema version: {}",
        library
            .schema_version()
            .context("cannot read the schema version")?
    );
    println!(
        "full-text search: {}",
        if library.has_full_text_search() {
            "yes"
        } else {
            "no"
        }
    );
    println!(
        "tracks: {}",
        library.track_count().context("cannot count tracks")?
    );
    println!(
        "artwork: {}",
        library.artwork_count().context("cannot count artwork")?
    );
    println!(
        "folders: {}",
        library.folders().context("cannot list folders")?.len()
    );
    Ok(())
}

/// Imports settings from a `winamp.ini` file.
fn import_winamp(
    config_path: &Path,
    loaded: &wa_config::Loaded,
    ini: &Path,
    write: bool,
) -> anyhow::Result<()> {
    let mut file = loaded.file.clone();
    let report = wa_config::import(ini, &mut file)
        .with_context(|| format!("cannot import {}", ini.display()))?;

    println!(
        "mapped {} key(s): {}",
        report.mapped.len(),
        report.mapped.join(", ")
    );
    println!("preserved {} key(s) under [legacy]", report.preserved);

    if write {
        wa_config::save(config_path, &file)
            .with_context(|| format!("cannot write {}", config_path.display()))?;
        println!("wrote {}", config_path.display());
    } else {
        println!("nothing was written; pass --write to save the imported settings");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ControlAction, parse_control};
    use std::time::Duration;
    use wa_core::PlayerCommand;

    #[test]
    fn transport_commands_are_recognised() {
        assert_eq!(
            parse_control("pause"),
            ControlAction::Command(PlayerCommand::Pause)
        );
        assert_eq!(
            parse_control("resume"),
            ControlAction::Command(PlayerCommand::Play)
        );
        assert_eq!(
            parse_control("next"),
            ControlAction::Command(PlayerCommand::Next)
        );
        assert_eq!(
            parse_control("previous"),
            ControlAction::Command(PlayerCommand::Previous)
        );
        assert_eq!(parse_control("quit"), ControlAction::Quit);
        assert_eq!(parse_control("exit"), ControlAction::Quit);
    }

    #[test]
    fn seek_parses_seconds_and_clamps_negatives() {
        assert_eq!(
            parse_control("seek 1.5"),
            ControlAction::Command(PlayerCommand::Seek {
                position: Duration::from_millis(1_500)
            })
        );
        assert_eq!(
            parse_control("seek -3"),
            ControlAction::Command(PlayerCommand::Seek {
                position: Duration::ZERO
            })
        );
    }

    #[test]
    fn unknown_input_is_reported() {
        assert_eq!(parse_control("frobnicate"), ControlAction::Unknown);
        assert_eq!(parse_control("seek later"), ControlAction::Unknown);
    }
}
