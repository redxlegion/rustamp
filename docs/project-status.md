# Project Status

**Authoritative record of progress.** Updated at the end of every milestone and after any verified change to scope, architecture, or behaviour. Nothing is marked implemented unless it was verified by a command or test recorded here.

| Field | Value |
|---|---|
| Project | `winamp-rs` — clean-room Rust reimplementation of the Winamp desktop player |
| Upstream reference | `alexfreud/winamp` `community` @ `0954e03b3acbc11b6c90298598db6b6469568d72` (read-only) |
| Rewrite root | `/Users/redlegion/Documents/rustrewrite/winamp-rs` (separate git repository) |
| Last update | 2026-12-20 |
| Current milestone | **M2 — Audio playback (vertical slice)** (next) |

## Milestone status

| Milestone | Status | Verified by |
|---|---|---|
| M0 — Discovery and architecture | ✅ complete | Documentation set below; upstream tree confirmed unmodified |
| M1 — Rust foundation | ✅ complete | `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo check --all-targets`, `cargo test --workspace` (72 tests) |
| M2 — Audio playback (vertical slice) | 🔄 next | — |
| M3 — Media management | ⬜ not started | — |
| M4 — User interface | ⬜ not started | — |
| M5 — Skinning | ⬜ not started | — |
| M6 — DSP and plugins | ⬜ not started | — |
| M7 — Advanced features | ⬜ not started | — |
| M8 — Production readiness | ⬜ not started | — |

## Completed work

### 2026-12-20 — M0: discovery and architecture

- Surveyed the upstream repository read-only: branch `community`, commit `0954e03b`, clean working tree, 150 buildable projects + 41 solution folders, 6,704 source files (~1.56 M lines) outside `Src/external_dependencies` (1.5 GB vendored).
- Mapped the audio pipeline (decoder-driven push; `In_Module`/`Out_Module` contracts; `out_ds`-only crossfade/gapless; Windows ACM resampling), both plugin generations (classic C ABI + Wasabi/Agave services), playlist/NDE/media library, both skin systems (classic `.wsz` + Wasabi XML with Maki scripts), networking, configuration, and the OS-specific surface.
- Verified the *absence* of tests, CI and contributor documentation upstream; verified the *presence* of the Wasabi skin/window engine with `win32`/`osx` backends.
- Wrote the documentation set: `docs/architecture/{current-state,component-inventory,assessment,migration-roadmap}.md`, `docs/compatibility/feature-matrix.md`, `docs/architecture/adr/0001…0012`, `docs/project-status.md`.

### 2026-12-20 — M1: Rust foundation

- Workspace scaffolded: root manifest (resolver 3, edition 2024, MSRV 1.89, workspace lints, release/dev profiles), `rust-toolchain.toml`, `deny.toml`, `.gitignore`, CI workflow.
- `wa-core`: `TrackId`/`PlaylistId`/`IdGen`, `StreamFormat`, `AudioBuffer`, `Volume`/`Pan` (with Winamp scale conversions), frame/duration conversions, `PlaybackState`, `PlayerCommand`, `PlayerEvent`, `CoreError`.
- `wa-config`: typed schema with defaults and validation, TOML load/save with **unknown-key preservation**, corrupt-file backup and recovery, atomic writes, platform paths with environment overrides.
- `wa-app`: `winamp-rs` binary with `version`, `config path`, `config show`, `doctor`; `tracing` diagnostics on stderr with `--log-level` / `WINAMP_RS_LOG` / configured level precedence; documented exit codes (0/1/2/3).
- Documentation: `README.md`, `CONTRIBUTING.md`, `docs/development/conventions.md`, `docs/testing/strategy.md`.
- **Bug found and fixed by a test during this milestone:** `frames_to_duration` truncated to nanoseconds, so `duration_to_frames(frames_to_duration(n))` returned `n − 1` at rates such as 22.05 kHz — a position read from the clock could not be fed back into a seek. The conversion now rounds up, and a test asserts exact round-trips across seven sample rates.

**Verification (run on macOS 27.2.1, rustc/cargo 1.100.1):**

```
cargo fmt --all -- --check                                  → clean
cargo clippy --workspace --all-targets -- -D warnings        → clean
cargo check --workspace --all-targets                        → clean
cargo test --workspace                                       → 72 passed, 0 failed
    wa-core 30 · wa-config 17 · wa-app unit 12 · wa-app CLI 13
./target/debug/winamp-rs version / doctor                    → correct output, exit 0
cargo metadata → highest dependency rust-version is 1.85 (≤ declared MSRV 1.89)
```

**Not yet verified:** the GitHub Actions workflow has not been executed (no remote repository yet); the MSRV and `cargo deny` jobs are intentionally non-blocking until the dependency graph is proven on CI.

## Decisions log

| ADR | Decision | Status |
|---|---|---|
| 0001 | Separate repository, clean-room, no upstream code or assets | Accepted |
| 0002 | Workspace + crate boundaries and dependency rules | Accepted |
| 0003 | Engine owns decode loop, mixer, resampler, clock | Accepted |
| 0004 | symphonia for decoding; explicit gaps for Opus/WavPack/modules | Accepted |
| 0005 | cpal behind `OutputSink`; `NullSink` for tests | Accepted |
| 0006 | lofty for tags and artwork | Accepted |
| 0007 | Versioned C-ABI plugin API; legacy bridge = study, no promise | Accepted |
| 0008 | winit + wgpu + purpose-built skin renderer (M4) | Accepted |
| 0009 | SQLite media library; NDE not imported | Accepted |
| 0010 | TOML config + `winamp.ini` import; thiserror/anyhow; tracing, no RT logging | Accepted |
| 0011 | Classic skins full fidelity; modern subset; Maki out of scope | Accepted |
| 0012 | rubato resampling; classic EQ/DSP contracts preserved | Accepted |

Smaller decisions made during M1 (no ADR required, recorded here):

- `clap` 4.6 for argument parsing; usage errors exit with code 2 via `try_parse` + `err.exit_code()`.
- `serde_json` as a `wa-core` dev-dependency only (identifier serialization test).
- Declared MSRV is 1.89 by policy (matches upcoming `lofty`/`rusqlite`); current dependencies need at most 1.85.
- `cargo deny` and MSRV CI jobs are non-blocking for now; both become blocking once proven.

## Known limitations and open items

- **Legal:** the upstream licence forbids distributing modified versions and forking; this project is private and clean-room. Publishing requires legal review and renaming (ADR-0001).
- **Modern skins:** full fidelity is blocked by the Maki VM (out of scope, ADR-0011).
- **Legacy plugins:** no binary-compatibility promise; feasibility study scheduled in M6 (ADR-0007).
- **Codec gaps:** Opus, WavPack and tracker modules are not covered by the pure-Rust decoder; each needs a decision (FFI vs defer) in M7.
- **NDE library data:** not importable without reverse-engineering the format; playlists and INI settings are importable.
- **Upstream gaps confirmed:** no playback-speed/pitch feature, no crossfade outside `out_ds`, no test suite or CI.
- **CI unexecuted:** the workflow file exists but has not run on a remote.

## Next highest-priority tasks (M2 — audio playback vertical slice)

1. Fixture generation script and committed fixtures (WAV, FLAC, Ogg Vorbis, MP3, M4A + malformed variants).
2. `wa-codec`: `Decoder` trait, symphonia probe/open/read/seek, exact frame counts, error taxonomy; per-format tests.
3. `wa-audio`: SPSC ring buffer, `OutputSink` trait, `NullSink`, underrun semantics.
4. `wa-audio`: decode thread, session lifecycle, position clock, pause/stop, seek protocol, volume/pan; resampling via `rubato` with preallocated buffers.
5. `wa-output-cpal`: device enumeration/selection, stream lifecycle, error callback → engine event.
6. `wa-playlist`: model, operations, M3U/M3U8/PLS import+export, directory scan; property tests.
7. `wa-player`: state machine, command/event channels, playlist integration, error propagation.
8. `wa-app`: `play`, `pause`, `resume`, `stop`, `seek`, `next`, `prev`, `status`, `playlist …`, `devices`.
9. Audio regression suite (decode exactness, seek accuracy, pause silence, underrun recovery, malformed inputs, no-device path) plus the no-allocation proof.

## Verification commands

```bash
# upstream untouched
git -C /Users/redlegion/Documents/rustrewrite/winamp status --porcelain   # expect: empty

# rewrite workspace
cd /Users/redlegion/Documents/rustrewrite/winamp-rs
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-targets
cargo test --workspace
```
