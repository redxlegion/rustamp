# winamp-rs

A clean-room Rust reimplementation of the classic Winamp desktop media player.

The goal is a modern, modular, cross-platform player that keeps what made Winamp special — its recognisable interface, codec breadth, playlist and media library workflow, skinning, and above all its extensibility — while replacing a 25-year-old C++/Win32 codebase with idiomatic Rust.

| | |
|---|---|
| Status | Milestone 1 (Rust foundation) complete; Milestone 2 (audio playback) next |
| Progress record | [`docs/project-status.md`](docs/project-status.md) |
| Roadmap | [`docs/architecture/migration-roadmap.md`](docs/architecture/migration-roadmap.md) |
| Feature compatibility | [`docs/compatibility/feature-matrix.md`](docs/compatibility/feature-matrix.md) |
| Licence | **Private project — no licence granted** (`UNLICENSED`); see [Legal](#legal) |

## Quick start

```bash
cargo build --workspace
cargo test --workspace
cargo run --bin winamp-rs -- doctor
```

The current binary exposes configuration and diagnostics only; audio playback arrives with Milestone 2.

```bash
winamp-rs version            # name and version
winamp-rs config path        # where configuration lives
winamp-rs config show        # effective configuration as TOML
winamp-rs doctor             # environment, paths and runtime status
winamp-rs --log-level debug doctor
```

## Workspace layout

| Crate | Purpose |
|---|---|
| `wa-core` | Leaf crate: identifiers, PCM types, gain controls, playback state, command/event vocabulary |
| `wa-config` | Configuration schema, TOML persistence with unknown-key preservation, platform paths |
| `wa-app` | Binary: argument parsing, diagnostics, command dispatch |

Crates for codecs, the audio engine, output backends, playlists, the media library, plugins, skins and the user interface are added by the milestones that need them — see [ADR-0002](docs/architecture/adr/0002-workspace-and-crate-boundaries.md).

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
