//! Command implementations.

use crate::cli::{Cli, Command, ConfigAction, LibraryAction, PlaylistAction};
use crate::logging;
use anyhow::{Context, bail};
use crossbeam_channel::{RecvTimeoutError, Sender};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wa_audio::{NullSink, OutputSink};
use wa_codec::SeekMode;
use wa_core::time::format_mmss;
use wa_core::{Pan, PlaybackState, PlayerCommand, PlayerEvent, StreamFormat, Volume};
use wa_output_cpal::{CpalSink, DeviceSelector};
use wa_player::{Player, PlayerEventKind, PlayerRequest, PlayerStatus, RepeatMode};
use wa_playlist::Playlist;
use wa_ui::{
    HostOptions, PlaylistRow, UiAction, UiApp, UiModel, UiSettings, host, render_snapshot,
};

/// Runs the command selected on the command line.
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
    logging::init(
        cli.log_level.as_deref(),
        &config.logging.level,
        cli.log_json || config.logging.json,
    )?;

    for warning in &loaded.warnings {
        tracing::warn!(%warning, "configuration was adjusted");
    }

    match &cli.command {
        Command::Version => print_version(),
        Command::Config { action } => match action {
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
        Command::Doctor => doctor(&paths, &config_path, &loaded),
        Command::Probe { path, seek } => probe(path, *seek)?,
        Command::Devices => devices()?,
        Command::Play {
            paths,
            null,
            device,
            volume,
            max_seconds,
            stdin,
        } => play(PlayArgs {
            paths: paths.clone(),
            null: *null,
            device: device.clone(),
            volume: *volume,
            max_seconds: *max_seconds,
            stdin: *stdin,
        })?,
        Command::Playlist { action } => match action {
            PlaylistAction::Show { path } => playlist_show(path)?,
            PlaylistAction::Create { output, paths } => playlist_create(output, paths)?,
        },
        Command::Library { action } => match action {
            LibraryAction::Scan { folders, db } => library_scan(&paths, folders, db.as_deref())?,
            LibraryAction::Search { query, db, limit } => {
                library_search(&paths, query, db.as_deref(), *limit)?;
            }
            LibraryAction::Stats { db } => library_stats(&paths, db.as_deref())?,
        },
        Command::Ui {
            paths,
            null,
            scale,
            snapshot,
            skin,
        } => ui(
            paths,
            *null,
            *scale,
            snapshot.as_deref(),
            skin.as_deref(),
            config,
        )?,
    }

    Ok(())
}

/// Prints the application name and version.
fn print_version() {
    println!("winamp-rs {}", env!("CARGO_PKG_VERSION"));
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

    println!("winamp-rs {}", env!("CARGO_PKG_VERSION"));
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

/// Lists the available output devices.
fn devices() -> anyhow::Result<()> {
    let devices = wa_output_cpal::list_devices().context("cannot list audio devices")?;

    if devices.is_empty() {
        println!("no audio output devices are available");
        return Ok(());
    }

    for device in devices {
        let marker = if device.is_default { " (default)" } else { "" };
        println!("{}{marker}", device.id);
        println!("    {}", device.name);
    }

    Ok(())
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
fn play(args: PlayArgs) -> anyhow::Result<()> {
    let (sink, output) = build_output(args.null, args.device.as_deref())?;
    let player = Player::start(sink, output).context("cannot start the player")?;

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
fn build_output(
    null: bool,
    device: Option<&str>,
) -> anyhow::Result<(Box<dyn OutputSink>, StreamFormat)> {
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

/// Starts the desktop interface, or renders a snapshot when `--snapshot` is given.
///
/// # Errors
///
/// Returns an error when the input files cannot be opened, the player cannot start, or
/// the windows cannot be created.
fn ui(
    paths: &[PathBuf],
    null: bool,
    scale: Option<u32>,
    snapshot: Option<&Path>,
    skin: Option<&Path>,
    config: &wa_config::Config,
) -> anyhow::Result<()> {
    let scale = scale.unwrap_or(config.ui.scale).max(1);

    if let Some(snapshot) = snapshot {
        let bytes = render_snapshot_from_files(paths, scale, skin)?;
        std::fs::write(snapshot, &bytes)
            .with_context(|| format!("cannot write snapshot to {}", snapshot.display()))?;
        println!("wrote {}", snapshot.display());
        return Ok(());
    }

    let (sink, output) = build_output(null, None)?;
    let player = Player::start(sink, output).context("cannot start the player")?;
    let settings = UiSettings {
        scale,
        skin: config.ui.skin.clone(),
        always_on_top: config.ui.always_on_top,
        ..UiSettings::default()
    };
    let always_on_top = settings.always_on_top;
    let mut app = UiApp::new(player, settings).context("cannot create the interface")?;
    if !paths.is_empty() {
        app.handle_action(UiAction::AddPaths(paths.to_vec()))
            .context("cannot open the input files")?;
    }
    let host_skin = skin.map(|path| wa_ui::SkinSource::Path(path.to_path_buf()));
    if host_skin.is_none() {
        match wa_skin::embedded_default() {
            Ok(skin) => app.set_active_skin(wa_ui::ActiveSkin::from_skin(skin)),
            Err(err) => {
                eprintln!(
                    "winamp-rs: embedded default skin failed to load ({err}); using the built-in skin"
                );
            }
        }
    }
    let skins_dir = wa_config::Paths::discover()
        .ok()
        .map(|paths| paths.data_dir().join("skins"));
    host::run(
        app,
        HostOptions {
            scale,
            always_on_top,
            skin: host_skin,
            skins_dir,
        },
    )
    .map_err(anyhow::Error::from)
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
    });
    model.playlist = rows;
    model.selected = if model.playlist.is_empty() {
        None
    } else {
        Some(0)
    };
    model.bands = (0..32).map(|i| ((i * 7 % 5) as f32) / 4.0).collect();

    let active = match skin {
        Some(path) => match wa_skin::load_file(path) {
            Ok(skin) => wa_ui::ActiveSkin::from_skin(skin),
            Err(err) => {
                eprintln!(
                    "winamp-rs: cannot load skin {} ({err}); rendering with the built-in skin",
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
        PlayerEvent::Error { message } => eprintln!("error: {message}"),
    }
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
