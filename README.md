# rustamp

A clean-room Rust reimplementation of the classic Winamp desktop media player.

The goal is a modern, modular, cross-platform player that keeps what made Winamp special — its recognisable interface, codec breadth, playlist and media library workflow, skinning, and above all its extensibility — while replacing a 25-year-old C++/Win32 codebase with idiomatic Rust.

| | |
|---|---|
| Status | Milestones 0–8 complete: architecture, foundation, audio playback, media management, user interface, skinning, DSP and plugins, advanced features, and production readiness (packaging, fuzzing, benchmarks, security review, documentation) |
| Progress record | [`docs/project-status.md`](docs/project-status.md) |
| Roadmap | [`docs/architecture/migration-roadmap.md`](docs/architecture/migration-roadmap.md) |
| Feature compatibility | [`docs/compatibility/feature-matrix.md`](docs/compatibility/feature-matrix.md) |
| User manual | [`docs/manual/cli.md`](docs/manual/cli.md) (command line) and [`docs/manual/install.md`](docs/manual/install.md) (installation) |
| Licence | **Private project — no licence granted** (`UNLICENSED`); see [Legal](#legal) |

## Quick start

```bash
cargo build --workspace
cargo test --workspace
```

Or install a packaged build: see [`docs/manual/install.md`](docs/manual/install.md).

## Commands

`rustamp` with no arguments opens the desktop interface; `rustamp ui` is an alias.

```bash
rustamp version                      # name and version
rustamp doctor                       # environment, paths, audio devices
rustamp config path | show           # configuration

rustamp probe track.flac             # decode a file and report what it contains
rustamp probe track.flac --seek 22050
rustamp devices                      # list output devices

rustamp play track.flac              # play through the default device
rustamp play --null a.flac b.flac    # play without an audio device
rustamp play --stdin track.flac      # read transport commands from stdin
rustamp playlist create out.m3u a.flac b.flac
rustamp playlist show out.m3u            # M3U, M3U8, PLS, XSPF, B4S, WPL, ASX

rustamp tag get track.flac             # print the tags of a file
rustamp tag set track.flac --title "Blue Skies" --artist "Test Artist"

rustamp library scan ~/Music             # index folders into the media library
rustamp library search "blue skies"      # full-text search
rustamp library stats                    # schema version and counts

rustamp plugins list                     # discover and load plugins, print their status

rustamp config import-winamp winamp.ini --write   # import classic settings
rustamp ui song.flac                # desktop interface
rustamp ui --snapshot shot.png song.flac   # render the windows to a PNG and exit
rustamp ui --skin theme.wsz song.flac    # use a skin file instead of the built-in default
```

With `--stdin`, the player accepts `pause`, `play`/`resume`, `stop`, `next`, `prev`,
`seek <seconds>` and `quit` on standard input while printing playback events.

Exit codes: `0` success, `1` runtime failure, `2` usage error, `3` configuration error,
`4` audio device error, `5` input file error.

## Workspace layout

| Crate | Purpose |
|---|---|
| `wa-core` | Leaf crate: identifiers, PCM types, gain controls, playback state, command/event vocabulary |
| `wa-config` | Configuration schema, TOML persistence with unknown-key preservation, platform paths |
| `wa-codec` | `Decoder` trait and symphonia-backed decoders (MP3, WAV, FLAC, Ogg Vorbis, AAC, ALAC, AIFF, MKV, ADPCM) |
| `wa-audio` | Engine: decode thread, ring buffer, resampler, mixer, gain, position clock, crossfade, WSOLA speed, device recovery, `OutputSink` |
| `wa-output-cpal` | cpal output backend (device enumeration and selection, latency reporting) |
| `wa-playlist` | Playlist model, operations, M3U/M3U8/PLS formats, directory scanning |
| `wa-player` | Transport state machine, playlist integration, event and status publication |
| `wa-net` | HTTP media source for streaming playback (`http`/`https`, seekable files and live streams) |
| `wa-metadata` | Tag and artwork reading and writing (ID3v1/v2, APEv2, Vorbis comments, MP4 `ilst`, RIFF INFO) |
| `wa-skin` | Skin archives (`.wsz`/`.zip`/`.wal`): classic sprite skins and the modern WasabiXML static subset |
| `wa-ui` | Retained-model windows rendered through a `Canvas` trait (software and `wgpu` backends), localised string table |
| `wa-app` | Binary: argument parsing, diagnostics, command dispatch |
| `wa-library` | SQLite media library with FTS5 search |
| `wa-plugin-api`, `wa-plugin-host` | Versioned C-ABI plugin tables and the in-process plugin host |

The crate boundaries and the dependency rules that keep them apart are recorded in [ADR-0002](docs/architecture/adr/0002-workspace-and-crate-boundaries.md).

## Documentation

- [`docs/architecture/`](docs/architecture/) — current state of the original codebase, component inventory, assessment, roadmap, and [ADRs](docs/architecture/adr/)
- [`docs/compatibility/`](docs/compatibility/) — feature-by-feature mapping from the original implementation
- [`docs/development/`](docs/development/) — engineering conventions and dependency policy
- [`docs/testing/`](docs/testing/) — test strategy, fixtures, and what "verified" means here

## Design in one paragraph

The original player lets each input plugin own a decode thread that pushes PCM into an output plugin, with DSP, EQ and visualisation injected as callbacks — which is why crossfade exists in exactly one output plugin and sample-rate conversion is delegated to Windows ACM. This rewrite inverts that: the engine owns the decode loop, mixer, resampler and clock, and codecs and outputs are implementations behind traits ([ADR-0003](docs/architecture/adr/0003-audio-pipeline-ownership.md)). Everything above the engine is headless and testable without an audio device or a window, so the same command/event channel drives the CLI, the future GUI, and plugins.

## Legal

This project is a **private, clean-room reimplementation**. The original Winamp source is licensed under the Winamp Collaborative License 1.0, which forbids distributing modified versions and forking, and does not license Winamp's trademarks. Accordingly:

- No code, assets, skins, bitmaps, strings or binaries from the original project are copied or shipped here.
- The original repository is used read-only as behavioural reference material.
- Crate and binary names must be changed, and a legal review performed, before any public distribution.

See [ADR-0001](docs/architecture/adr/0001-project-separation-and-clean-room.md).

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md).
