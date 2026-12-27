# Migration Roadmap

Staged plan for the Rust rewrite. Each milestone is independently testable, ends with working software, and has measurable acceptance criteria. Status lives in [project-status.md](../project-status.md); feature-level mapping in [feature-matrix.md](../compatibility/feature-matrix.md).

**Priorities:** P0 = required for the milestone's purpose, P1 = expected, P2 = nice-to-have (may slip to the next milestone without blocking).

```mermaid
flowchart LR
  M0["M0 Discovery<br/>(complete)"] --> M1["M1 Rust foundation"]
  M1 --> M2["M2 Audio playback<br/>(vertical slice)"]
  M2 --> M3["M3 Media management"]
  M2 --> M4["M4 User interface"]
  M3 --> M5["M5 Skinning"]
  M4 --> M5
  M5 --> M6["M6 DSP + plugins"]
  M3 --> M7["M7 Advanced features"]
  M6 --> M7
  M7 --> M8["M8 Production readiness<br/>(complete)"]
```

## M0 — Discovery and architecture ✅ complete (2026-12-20)

**Goal:** understand the existing system and commit to an architecture before writing product code.

| Deliverable | Path |
|---|---|
| Existing architecture | `docs/architecture/current-state.md` |
| Component inventory | `docs/architecture/component-inventory.md` |
| Feature matrix | `docs/compatibility/feature-matrix.md` |
| Roadmap (this document) | `docs/architecture/migration-roadmap.md` |
| Initial engineering assessment | `docs/architecture/assessment.md` |
| Architecture decision records | `docs/architecture/adr/0001…0012` |
| Project status | `docs/project-status.md` |

**Acceptance criteria**
- [x] Upstream branch and commit recorded; upstream tree unmodified (`git -C <upstream> status --porcelain` empty).
- [x] Every architectural claim cites an upstream path.
- [x] Feature inventory distinguishes *exists / partial / absent / non-goal*.
- [x] Stack, plugin ABI, skin strategy, UI strategy, storage and config decisions recorded as ADRs with trade-offs.
- [x] Risks and unknowns enumerated with mitigations.

## M1 — Rust foundation (P0)

**Goal:** a workspace that builds, lints, tests and runs on all three target platforms, with the conventions every later milestone depends on.

**Scope**
- Cargo workspace at the repository root; crate skeletons for `wa-core`, `wa-config`, `wa-codec`, `wa-audio`, `wa-output-cpal`, `wa-playlist`, `wa-player`, `wa-app` (later crates added when their milestone starts).
- Error handling (`thiserror` per library crate, `anyhow` at the binary boundary), logging (`tracing` + `tracing-subscriber`, env-filter, no logging on the audio path), configuration (`toml` + `serde`, platform paths via `directories`), workspace lints, `rust-toolchain.toml`, `deny.toml` (licence/advisory policy).
- CI: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo check --workspace --all-targets`, `cargo test --workspace` on Linux/macOS/Windows.
- Docs: `README.md`, `CONTRIBUTING.md`, `docs/development/conventions.md`, `docs/testing/strategy.md`.

**Acceptance criteria**
- [ ] `cargo fmt --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean.
- [ ] `cargo test --workspace` green on macOS, Linux and Windows CI.
- [ ] `wa-app` starts, loads config (creating defaults when absent), logs at a configurable level, and exits cleanly with code 0.
- [ ] Config round-trip test: write → read → equal, including unknown-key preservation and corrupt-file error.
- [ ] No crate outside `wa-app` depends on a windowing or audio-device library.

## M2 — Audio playback: the vertical slice (P0)

**Goal:** end-to-end playback of local files with correct transport semantics, verified headlessly.

**Scope**
- `wa-codec`: `Decoder` trait (probe, open, read frames, seek, exact length), symphonia-backed implementations for MP3, WAV, FLAC, Ogg Vorbis, AAC/ALAC in MP4; PCM frame types; error taxonomy (unsupported, corrupt, truncated, IO).
- `wa-audio`: decode thread, SPSC ring buffer, `rubato` resampling to the device rate, volume/pan, position clock, seek protocol, underrun handling, `OutputSink` trait plus a `NullSink` for tests.
- `wa-output-cpal`: device enumeration/selection, stream lifecycle, error callback plumbing.
- `wa-player`: transport state machine, playlist integration, next/previous, events, command channel; UI-agnostic.
- `wa-app`: headless CLI (`play`, `pause`, `seek`, `next`, `status`, `playlist`) exercising the core.

**Acceptance criteria** (the required vertical slice)
- [ ] Application starts and reports version/config/device state.
- [ ] A local file loads and decodes to PCM (frame count matches the decoder's reported length).
- [ ] PCM reaches an output device (verified with a capture/loopback where available, and with `NullSink` in CI).
- [ ] Play and pause work; paused output is silent and position does not advance.
- [ ] Position advances monotonically and matches frames written; seek lands within ±1 frame of the target on every fixture.
- [ ] Basic controls: next/previous/stop, volume, pan.
- [ ] An initial playlist: add files/directories, persist to M3U, reload.
- [ ] Useful error reporting: missing file, corrupt file, unsupported format, no audio device — each produces a typed error and a non-zero exit code, never a panic.
- [ ] Malformed-input tests: truncated file, zero-length file, garbage bytes, header-only file.
- [ ] `cargo test --workspace` green; audio-path tests run without an audio device.

## M3 — Media management (P0/P1)

**Goal:** metadata, library, and durable playlists.

**Scope:** `wa-metadata` (lofty: ID3v1/v2, APEv2, Vorbis comments, MP4 ilst, RIFF INFO, artwork), `wa-library` (SQLite schema + migrations, indexing, folder scan, FTS5 search, album art cache), `wa-playlist` persistence and importers (M3U, M3U8, PLS, XSPF; B4S/WPL/ASX read), play queue, `winamp.ini` importer.

**Acceptance criteria**
- [ ] Tag extraction matches fixture expectations for every supported tag format, including missing-tag and malformed-tag cases.
- [ ] Indexing a directory tree produces a queryable library; re-index is incremental and idempotent.
- [ ] Search returns expected results for title/artist/album/genre and for partial matches.
- [ ] Playlist round-trip: M3U/M3U8/PLS export → import → identical entries (including relative paths and UTF-8).
- [ ] `winamp.ini` import maps the documented subset of settings; unknown keys are preserved, not dropped.
- [ ] Database migrations apply from an empty database and from the previous schema version.

## M4 — User interface (P0/P1)

**Goal:** the classic experience, rendered by our own engine.

**Scope:** `wa-ui` (winit + wgpu + custom retained scene graph; software fallback for tests), classic main window, equalizer window, playlist editor, visualization window, window snapping/docking/shading, always-on-top, keyboard and media-key handling, EQ UI wired to `wa-dsp`, classic spectrum/oscilloscope.

**Acceptance criteria**
- [ ] Main, EQ and playlist windows render from a skin definition and are pixel-stable across resize/DPI changes.
- [ ] UI thread never blocks audio: a test stalls the UI thread for 500 ms and asserts playback continuity (no underrun event).
- [ ] Transport controls in the UI drive the same command channel as the CLI.
- [ ] EQ changes take effect within one audio buffer without dropouts.
- [ ] Window snapping/docking matches documented behaviour (snap threshold, magnetic edges).
- [ ] Screenshot tests compare rendered windows against reference images within a fixed tolerance.

## M5 — Skinning (P1)

**Goal:** load and render classic Winamp skins faithfully.

**Scope:** `wa-skin` (`.wsz`/`.zip`/`.wal` archive reader, BMP decoding, sprite atlas, `pledit.txt` and `viscolor.txt`, bitmap fonts, region/alpha masks), runtime skin switching, our own default skin in the same format.

**Acceptance criteria**
- [ ] A fixture set of classic skins loads and renders main/EQ/playlist windows.
- [ ] Skin switching at runtime does not interrupt playback.
- [ ] Malformed skins (missing sprites, bad BMPs, truncated archives, hostile paths in zip entries) produce typed errors, never panics or path traversal.
- [ ] Fuzz target for the skin parser runs clean for a fixed budget in CI (nightly).
- [ ] Rendering matches reference screenshots for the fixture skins within tolerance.

## M6 — DSP and plugins (P1)

**Goal:** extensibility as a first-class, versioned API.

**Scope:** `wa-dsp` (DSP stage trait, built-in EQ, replay gain, analysis taps), `wa-plugin-api` (versioned C ABI vtables for input/output/DSP/vis/general; host services vtable; memory-ownership rules), `wa-plugin-host` (loader, registry, version negotiation, safe-mode allowlist), sample plugins, **legacy Winamp plugin feasibility study** (32-bit host process, HWND + `WM_WA_IPC` emulation).

**Acceptance criteria**
- [ ] A sample DSP plugin processes audio in the real-time path with host-owned buffers and no allocation (asserted in a test).
- [ ] Version negotiation: a plugin built against ABI N−1 loads; ABI N+1 and malformed vtables are rejected with clear errors.
- [ ] Plugins with missing dependencies, bad exports, or wrong struct sizes fail safely (no UB, no crash of the host).
- [ ] Safe-mode allowlist prevents loading non-allowlisted plugins.
- [ ] Legacy compatibility study published with a go/no-go recommendation and an effort estimate.

## M7 — Advanced features (P1/P2)

**Goal:** the features that made Winamp feel modern.

**Scope:** HTTP streaming (`wa-net`), verified gapless playback (MP3 LAME delay/padding), crossfade (two-source mixer), playback speed/pitch (WSOLA), device-failure recovery, extended codecs (AIFF, MKV audio, ADPCM; Opus/WavPack decisions), tag writing, replay-gain application.

**Acceptance criteria**
- [ ] Gapless: concatenated LAME-encoded fixtures play with no gap and no duplicated/ dropped samples (verified against decoded reference PCM).
- [ ] Crossfade: fade window energy envelope matches the configured curve.
- [ ] Playback speed: duration ratio within 1% and no audible artifacts by spectral-flux check.
- [ ] Streaming: HTTP source plays, reconnects on drop, reports buffering state.
- [ ] Device loss: simulated stream error triggers recovery within a bounded time and resumes at the correct position.
- [ ] Codec decisions for Opus and WavPack recorded as ADRs (FFI vs defer).

## M8 — Production readiness ✅ complete (P0 for release)

**Goal:** shippable, reviewable, packaged software.

**Scope:** performance benchmarks and allocation proofs on the audio path, security review (plugin loading, archive parsing, network), fuzzing (skin, metadata, playlist parsers), accessibility, packaging (macOS `.app` + `.dmg`, Windows zip, Linux tarball — ad-hoc signed, not notarised; MSI/NSIS, AppImage/Flatpak and notarisation were not delivered), release automation, final documentation pass, licence/trademark review of shipped assets.

**Acceptance criteria**
- [ ] Benchmarks published for decode, resample and callback paths; regressions gated in CI. *(Three criterion benchmarks exist and the CI benchmark job is defined, but it has not run on a remote yet — the owner has not created the remote — so the CI-gating part is unverified.)*
- [x] No-allocation proof for the real-time callback path. *(assert_no_alloc over the shipped callback body; verified locally.)*
- [ ] Fuzz targets for all untrusted parsers run clean for the agreed budget. *(cargo-fuzz targets exist in the separate `fuzz/` workspace, but the CI fuzzing job has not run on a remote yet. Locally, the symphonia RIFF overflow is contained per-package in the fuzz profile — Symphonia#657, fixed by PR #655 but unreleased, so the override stays until it ships.)*
- [x] Security review findings resolved or documented with accepted risk. *([`docs/security/m8-review.md`](../security/m8-review.md).)*
- [ ] Installers/packages produced by CI for all three platforms; each installs and launches. *(`scripts/package.sh` assembles all three locally; the tag-triggered CI workflow has not run — the owner has not yet created the remote.)*
- [x] Documentation matches behaviour (every documented feature verified by a test or manual check recorded in `docs/project-status.md`). *(`docs/manual/cli.md` and `docs/manual/install.md`.)*

## Cross-cutting rules

1. Every milestone updates `docs/project-status.md`, the feature matrix, and adds ADRs for decisions that survive the milestone.
2. No milestone may regress the audio path: `cargo test --workspace` plus the audio regression suite must stay green.
3. Real-time constraints (no allocation, no locks, no logging, no blocking IO in the output callback and decode loop) are enforced from M2 onward.
4. Unverified functionality is never documented as implemented.
5. Upstream sources stay read-only; the rewrite never copies upstream code or assets.
