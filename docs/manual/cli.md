# Command-line manual

`rustamp` is a desktop audio player. Run it with no arguments and it opens
the desktop interface; every subcommand below is a headless alternative that
does one job and exits. The global options `--log-level`, `--log-json`,
`--backend` and `--config` may appear before or after the subcommand.

```bash
rustamp --help            # list the commands
rustamp <command> --help  # options for one command
```

Exit codes: `0` success, `1` runtime failure, `2` usage error (also emitted
by the argument parser), `3` configuration or application directories could
not be read or written, `4` audio device error, `5` input file error.

## No command: the desktop interface

```bash
rustamp
```

Opens the desktop window. `rustamp ui` is an alias for the same thing, with
extra options:

```bash
rustamp ui song.flac                 # open the window with a file loaded
rustamp ui --null song.flac          # play through a null sink (no device)
rustamp ui --scale 2 song.flac       # integer window scale factor
rustamp ui --skin theme.wsz song.flac # use a skin file instead of the built-in default
rustamp ui --snapshot shot.png song.flac # render the four windows to a PNG and exit
```

## `version`

```bash
rustamp version
```

Prints the program name and version.

## `config`

Inspect or import configuration.

```bash
rustamp config path          # print the path of the configuration file
rustamp config show          # print the effective configuration as TOML
rustamp config import-winamp winamp.ini          # preview an import
rustamp config import-winamp winamp.ini --write  # write the imported settings
```

`import-winamp` reads a classic `winamp.ini`. Volume, pan, replay-gain
preamp and shuffle are mapped; every other key is preserved verbatim under
`[legacy]`. Without `--write` nothing is changed.

## `doctor`

```bash
rustamp doctor
```

Reports the environment, configuration and runtime status: paths, audio
devices, and whether the configuration loads cleanly.

## `probe`

Decode a file and report what it contains, without playing it:

```bash
rustamp probe track.flac
rustamp probe track.flac --seek 22050   # also seek to frame 22050 and report the landing frame
```

## `devices`

```bash
rustamp devices
```

Lists the audio output devices. The identifiers printed here are the ones
`play --device` accepts.

## `play`

```bash
rustamp play track.flac
rustamp play --null a.flac b.flac        # no audio device needed
rustamp play --device <id> track.flac
rustamp play --volume 0.5 track.flac     # 0.0 to 1.0
rustamp play --max-seconds 10 track.flac # stop after ten seconds
rustamp play --stdin track.flac          # read transport commands from stdin
```

`play` takes one or more files or `http(s)://` URLs, in order. With
`--stdin`, lines on standard input drive playback: `pause`, `play`/`resume`,
`stop`, `next`, `prev`/`previous`, `seek <seconds>` and `quit`/`exit`;
playback events are printed as they happen.

## `playlist`

```bash
rustamp playlist show list.m3u
rustamp playlist create out.m3u a.flac b.flac
```

`show` prints the entries of a playlist file: `.m3u`, `.m3u8` and `.pls`,
plus the XML formats XSPF, B4S, WPL and ASX. `create` writes
a playlist file containing the given tracks, in order.

## `tag`

```bash
rustamp tag get track.flac
rustamp tag set track.flac --title "Blue Skies" --artist "Test Artist"
```

`get` prints the tags of a file. `set` changes only the fields supplied;
the others keep what the file holds. Repeatable fields (`--artist`,
`--genre`) may be given more than once. Numeric fields: `--year`,
`--track`, `--track-total`, `--disc`, `--disc-total`; text fields:
`--title`, `--album`, `--album-artist`, `--comment`, `--composer`,
`--isrc`.

## `library`

```bash
rustamp library scan ~/Music
rustamp library scan --db PATH ~/Music
rustamp library search "blue skies"
rustamp library stats
```

`scan` indexes audio files below the given folders into the media library
and accepts `--db PATH` to use a specific library database instead of
the platform default. Plain-text search falls back to `LIKE` when FTS5
is unavailable.
`search` takes a query, `--limit` (default 50) and an optional `--db PATH`
to use a specific library database instead of the platform default.
`stats` prints the schema version and counts; it also accepts `--db`.

## `plugins`

```bash
rustamp plugins list
```

Discovers and loads plugins, printing their category, id, name and status.
The safe-mode allowlist (`plugins.allowlist` in the configuration) names
plugin *file names* (without the extension, e.g. `dsp_reverb`) — the only
name the host knows before it opens a library — not the ids plugins
declare. `plugins.output` and `plugins.settings` hold header ids instead.

## Global options

| Flag | Meaning |
|---|---|
| `--log-level <LEVEL>` | `trace`, `debug`, `info`, `warn` or `error`. Takes precedence over `RUSTAMP_LOG` and the configured level. |
| `--log-json` | Emit logs as JSON lines instead of human-readable text. |
| `--backend <BACKEND>` | `auto` uses the GPU when the machine has one, `gpu` asks for the GPU and falls back to the software canvas when it cannot be used, `vulkan` and `gl` ask for one backend of the GPU, and `software` never touches the GPU. |
| `--config <PATH>` | Use a specific configuration file instead of the platform default. |

Environment: `RUSTAMP_LOG` sets the log level when `--log-level` is not
given. `RUSTAMP_CONFIG_DIR`, `RUSTAMP_DATA_DIR` and `RUSTAMP_CACHE_DIR`
override the platform directories (see [install.md](install.md)).

Security note: plugin loading, skin archives and network input are
reviewed in [`docs/security/m8-review.md`](../security/m8-review.md).
