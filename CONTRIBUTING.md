# Contributing

## Ground rules

1. **Clean room.** Never copy code, assets, skins, bitmaps, strings or binaries from the original Winamp source. Read it to understand behaviour, then write new code. The original repository is read-only reference material ([ADR-0001](docs/architecture/adr/0001-project-separation-and-clean-room.md)).
2. **Working software over theory.** Every change ends with something testable. Documentation must describe what exists and is verified — never what is planned.
3. **Small, coherent changes.** One concern per change; a reviewer should be able to reject one part without losing the rest.
4. **The audio path is sacred.** Real-time constraints (no allocation, no locks, no logging, no blocking I/O in the output callback and decode loop) are enforced from Milestone 2 onward.
5. **Explain decisions that outlive the change.** Anything that constrains future work goes into an ADR under `docs/architecture/adr/`.

## Before you start

- Read [`docs/development/conventions.md`](docs/development/conventions.md) — toolchain, lints, crate boundaries, error handling, dependency policy, exit codes.
- Read [`docs/testing/strategy.md`](docs/testing/strategy.md) — what must be tested and how.
- Check [`docs/project-status.md`](docs/project-status.md) for the current milestone and next tasks.

## Required checks

Every change must pass the same commands CI runs:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-targets
cargo test --workspace
```

Tests must not require an audio device, a display, or network access. Fixtures are committed and tiny.

## Adding a dependency

Dependencies are a long-term cost. Before adding one:

1. State what problem it solves and why the standard library or an existing dependency cannot.
2. Check maintenance activity, licence (must be compatible with a private project and the policy in `deny.toml`), MSRV (must not exceed the workspace `rust-version`), platform support, and API stability.
3. Prefer pure-Rust crates; isolate any `unsafe` or FFI surface behind a small, documented module.
4. Record the choice in the relevant ADR (or add one) and note it in the conventions document's approved-dependency list.

## Adding a crate

Follow [ADR-0002](docs/architecture/adr/0002-workspace-and-crate-boundaries.md): create a crate when a milestone needs it, keep dependency direction one-way, and never let windowing, GPU, async-runtime or database dependencies leak into the audio path or the plugin API.

## Documentation duties

When behaviour changes:

- Update [`docs/compatibility/feature-matrix.md`](docs/compatibility/feature-matrix.md) for feature status.
- Update [`docs/project-status.md`](docs/project-status.md) with what was implemented, how it was verified, and what remains.
- Add or amend an ADR for decisions with lasting consequences.
- Update user-facing documentation (`README.md`, CLI help) in the same change.

## Commit style

- One logical change per commit; present-tense subject line (`add ring buffer flush on seek`).
- Reference the milestone or ADR when relevant (`M2: ...`, `ADR-0003: ...`).
- Never commit generated artifacts other than test fixtures.

## Reporting problems

Include: what you expected, what happened, the exact command, the output of `winamp-rs doctor`, and — for playback issues — the log at `--log-level debug` plus any underrun or device events.
