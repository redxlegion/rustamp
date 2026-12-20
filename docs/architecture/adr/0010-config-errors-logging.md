# ADR-0010 — Configuration, error handling and diagnostics

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Upstream persists everything in INI files (`winamp.ini` via `_r_i`/`_w_i` wrappers, `paths.ini` via `LoadPathsIni()`, plus registry entries), with plugins receiving the INI path through `IPC_GETINIFILE`/`IPC_GETINIDIRECTORY`. Errors are handled ad hoc (return codes, message boxes). There is no structured logging. The rewrite needs typed errors, structured diagnostics, and a configuration format that is pleasant to edit — while still being able to import a user's existing `winamp.ini`.

## Decision

**Configuration**
- Primary format: **TOML** (`toml` 1.2 + `serde`), one file per concern group in the platform config directory (`directories` 6): `config.toml` (settings), plus data files (playlists, library DB, skins) in the platform data directory.
- Unknown keys are preserved on save (forward compatibility); unknown *values* of known keys fall back to defaults with a warning.
- Corrupt or unreadable config never crashes startup: the app logs, backs up the bad file, and starts with defaults.
- A dedicated **`winamp.ini` importer** (M3) maps a documented subset of upstream settings; anything unmapped is copied into a `legacy` table so nothing is silently lost.

**Errors**
- Libraries: `thiserror` 2 enums, one per crate, small and stable; no `anyhow` in libraries.
- Binary boundary: `anyhow` 1 for context and reporting; every CLI failure maps to a documented exit code.
- Errors that reach the user carry: what failed, which file/device, and what to try next.

**Diagnostics**
- `tracing` 0.1 + `tracing-subscriber` 0.3 with env filter (`WAMP_LOG` / `RUST_LOG`-style), optional JSON output, and a `--log-level` flag.
- **No logging on the real-time audio path** (output callback, decode loop). Diagnostics there are atomic counters and events surfaced through the player event stream.
- A `doctor`/`status` command reports versions, config paths, device state and audio counters.

## Consequences

- Config is typed, reviewable and diff-friendly; the INI importer preserves the migration path.
- Two config formats exist during migration (TOML canonical, INI import-only) — documented, not a runtime ambiguity.
- Typed errors make library APIs stable and testable; `anyhow` stays at the edge.
- The no-logging-on-RT rule requires discipline and a test/lint convention (see `docs/development/conventions.md`).

## Alternatives considered

- **Keep INI as the primary format** — matches upstream and simplifies migration, but weak typing, no nesting, and awkward escaping. Rejected; INI remains importable.
- **`figment`/`config` crates** — layered configuration we do not need; extra dependency. Rejected.
- **`log` + `env_logger`** — adequate but lacks spans/structured fields for diagnosing playback issues. Rejected.
- **`eyre`/`color-eyre`** — nice reports; `anyhow` is sufficient and more widely understood. Rejected.
