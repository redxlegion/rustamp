# ADR-0002 — Cargo workspace and crate boundaries

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

The brief asks for a modular workspace with clean boundaries, no monolithic files, and no unnecessary abstractions. The system has genuinely different concerns: a real-time audio path, untrusted parsers (codecs, playlists, skins, metadata), a plugin ABI, storage, and a GUI. Dependency direction matters more than crate count: the audio path must not pull in windowing, GPU, async runtimes or database code, and the plugin ABI must not inherit our dependency graph.

## Decision

Use a single Cargo workspace with these crates and dependency rules:

| Crate | Purpose | May depend on |
|---|---|---|
| `wa-core` | ids, time, PCM types, commands/events, shared error traits | `std`, `serde` |
| `wa-plugin-api` | versioned `#[repr(C)]` plugin vtables | `std` only |
| `wa-config` | config schema, TOML IO, `winamp.ini` import, paths | `wa-core` |
| `wa-codec` | `Decoder` trait + symphonia backends + probing | `wa-core` |
| `wa-metadata` | tags and artwork | `wa-core` |
| `wa-dsp` | DSP stages, EQ, replay gain, analysis taps | `wa-core` |
| `wa-audio` | engine: decode thread, ring buffer, resampler, mixer, clock, `OutputSink` trait | `wa-core`, `wa-codec`, `wa-dsp` |
| `wa-output-cpal` | cpal implementation of `OutputSink` | `wa-audio` |
| `wa-playlist` | model, operations, importers/exporters | `wa-core` |
| `wa-library` | SQLite media library | `wa-core`, `wa-metadata` |
| `wa-player` | transport state machine, queue, command/event channels | `wa-core`, `wa-audio`, `wa-playlist` |
| `wa-plugin-host` | plugin loading, registry, version negotiation | `wa-plugin-api`, `wa-core` |
| `wa-skin` | skin archives, sprites, bitmap fonts, layout data | `wa-core` |
| `wa-ui` | renderer and classic window layout | `wa-player`, `wa-skin`, `wa-config` |
| `wa-net` | HTTP streaming sources | `wa-core`, `wa-codec` |
| `wa-app` | binary wiring, CLI and GUI entry points | all of the above |

**Rules**
1. Only `wa-output-cpal` may depend on `cpal`; only `wa-ui` on `winit`/`wgpu`; only `wa-net` on `tokio`/`reqwest`; only `wa-library` on `rusqlite`.
2. `wa-audio` defines `OutputSink`; backends live in separate crates (null sink lives in `wa-audio` for tests).
3. No crate except `wa-app` may depend on `anyhow`; libraries use typed errors.
4. Crates are created when their milestone starts; empty placeholder crates are not added early.

**Merge/split criteria:** merge two crates when they share a test story, have no dependency-isolation benefit and are always changed together; split when a crate acquires a heavy, platform-specific or security-sensitive dependency that the rest of the workspace should not link.

## Consequences

- Headless tests never link a window system or an audio device library.
- Plugin authors depend on a zero-dependency crate.
- Some cross-crate plumbing (events, ids) lives in `wa-core`; `wa-core` must stay small and stable.
- More crates means more `Cargo.toml` maintenance; workspace-level dependency and lint tables keep this manageable.

## Alternatives considered

- **Single crate with modules** — simplest, but couples the audio path to GUI/DB/async deps and makes the plugin API inherit everything. Rejected.
- **One crate per logical component from the brief (17+)** — more boundaries than the code justifies at this stage; several would be near-empty for years. Rejected in favour of creating crates when a milestone needs them.
- **Split `wa-audio` into `wa-engine` + `wa-mixer` + `wa-resample`** — premature; revisit if the engine file set grows beyond a comfortable size.
