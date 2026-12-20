# Testing Strategy

Tests exist to catch consumer-visible defects, not to mirror implementation. A test that cannot fail for a reason a user would care about does not belong in the suite.

## Layers

| Layer | Tooling | Scope | Requirements |
|---|---|---|---|
| Unit | `cargo test` | Pure functions, type invariants, parsers, conversions | Fast, deterministic, no I/O beyond temp files |
| Integration | `cargo test` (`tests/`) | Cross-crate behaviour, CLI end to end, engine + sink | No audio device, no display, no network |
| Property | `proptest` | Parsers, playlist operations, frame/time conversions | Shrinkable, fixed seeds in CI |
| Snapshot | `insta` | Playlist/config import-export output | Reviewed snapshots, no churn |
| Real-time proof | `assert_no_alloc` | Decode loop and sink callback in steady state | Fails if any allocation occurs |
| Fuzz | `cargo-fuzz` (nightly job) | Untrusted parsers: codecs, playlists, skins, metadata | Bounded budget, crash artifacts committed as regression tests |
| Benchmark | `criterion` | Decode, resample, callback, library queries | Regression gates once baselines exist |

## Hard rules

1. **No device, no display, no network.** Audio tests use a null sink; UI tests use the software rasteriser; network tests use local fixtures or an in-process server.
2. **Fixtures are committed, tiny and licence-clean.** Synthesised audio and generated playlists only — never assets from the original project. Generation scripts live in `scripts/` and are re-runnable.
3. **Deterministic.** No wall-clock dependence in assertions, no sleeps for synchronization (use channels/events), fixed seeds for property tests.
4. **Error paths are tested.** Missing files, truncated files, garbage bytes, absent metadata, unavailable devices, interrupted playback.
5. **A failing test must explain itself.** Assert on behaviour and values, not on the presence of code.

## What each area must cover

| Area | Must test |
|---|---|
| Core types (`wa-core`) | Invariants (clamping, NaN handling, conversions), exact round-trips, boundary values |
| Configuration | Defaults, round-trip, unknown-key preservation, corrupt-file recovery, out-of-range values, path resolution |
| Codecs (`wa-codec`, M2) | Exact decoded frame counts per fixture, seek accuracy, EOF behaviour, malformed input, unsupported format |
| Engine (`wa-audio`, M2) | Position clock, pause/resume, seek protocol, underrun handling, volume/pan application, resampler ratios |
| Output (`wa-output-cpal`, M2) | Device enumeration and selection with no device present; error callback plumbing |
| Playlist (M2) | Operations and their invariants, import/export round-trips, malformed playlists |
| Player core (M2) | State machine transitions, command→event sequences, error propagation |
| CLI (M2) | Exit codes, stdout/stderr separation, flag handling |
| Skins (M5) | Malformed archives, path traversal, hostile zip entries, bad bitmaps |
| Plugins (M6) | ABI version negotiation, malformed vtables, missing exports, safe-mode allowlist |
| Library (M3) | Migrations, incremental indexing, search correctness, artwork caching |

## Real-time verification

From Milestone 2, a test wraps the decode loop and the sink callback in `assert_no_alloc` and runs a steady-state playback session. Any allocation fails the test. This is the mechanical proof behind the "no allocation on the audio path" rule.

## Fixtures

- Location: `tests/fixtures/` (workspace-level) plus per-crate fixtures where isolation helps.
- Contents: short synthesized tones (WAV, FLAC, Ogg Vorbis, MP3, M4A), malformed variants (truncated, header-only, garbage), playlists in every supported format, small skin archives (M5).
- Size budget: each fixture well under 100 kB; the suite must stay fast.
- Generation: `scripts/` contains re-runnable generators; fixtures are regenerated and reviewed when formats or requirements change.

## CI

| Job | Platforms | Blocking |
|---|---|---|
| fmt / clippy / check / test | Linux, macOS, Windows | yes |
| MSRV (1.89) | Linux | not yet — becomes blocking once the dependency graph is proven |
| Dependency policy (`cargo deny`) | Linux | not yet — becomes blocking once the dependency set stabilises |
| Fuzz (nightly) | Linux | non-blocking, reports crashes as issues |

## Manual verification

Anything that genuinely needs a human or a real device (audible glitch checks, device hot-unplug, installer runs) is recorded in [`docs/project-status.md`](../project-status.md) with the date, the command, and the observed result. Unrecorded manual checks do not count as verification.
