# Engineering Conventions

Applies to every crate in the workspace. Decisions with lasting consequences are recorded as ADRs under `docs/architecture/adr/`.

## Toolchain

| Item | Value |
|---|---|
| Edition | 2024 |
| MSRV | 1.89 (`rust-version` in the workspace manifest) |
| Toolchain pin | `rust-toolchain.toml` → `stable` with `rustfmt` and `clippy` |
| Lints | workspace table; CI runs `clippy --all-targets -- -D warnings` |

Workspace lints: `unsafe_code`, `missing_docs`, `missing_debug_implementations`, `rust_2018_idioms`, `clippy::all`, `clippy::pedantic`, with a short curated allow-list (see `Cargo.toml`). Adding an allow-list entry requires a comment explaining why.

## Crate boundaries

Dependency direction is one-way and enforced by review plus `cargo tree` checks:

- `wa-core` and `wa-plugin-api` depend on `std` (and `serde` for `wa-core`) only.
- `wa-config` depends on `tracing` to report the one-time migration of the legacy `winamp-rs` directories; it is the only library crate besides `wa-app` that logs.
- Only `wa-output-cpal` may depend on `cpal`; only `wa-ui` on `winit`, `softbuffer`, `font8x8`, `png`, `wgpu` and `pollster`; only `wa-net` on `reqwest` (blocking, the default `native-tls` backend); only `wa-library` on `rusqlite`; only `wa-playlist` on `roxmltree`; only `wa-skin` on `zip` and `roxmltree`.
- `wa-audio` defines `OutputSink`; backends implement it in separate crates.
- `wa-plugin-api` is the zero-dependency C-ABI crate (five `#[repr(C)]` vtables, factory exports); `wa-plugin-host` is the only crate that loads plugin libraries (`libloading`) and adapts their tables into `Decoder`, `OutputSink`, `DspStage` and vis dispatch. Sample plugins (`wa-plugin-sample-*`) depend only on `wa-plugin-api`.
- No library crate depends on `anyhow`.
- Crates are created when their milestone starts; no empty placeholders.

See [ADR-0002](../architecture/adr/0002-workspace-and-crate-boundaries.md).

## Error handling

- Libraries: one `thiserror` enum per crate, small and stable; variants name the failing value.
- Binary: `anyhow` for context and reporting.
- Never silently swallow an error. Recovery (for example a corrupt configuration file) must be explicit, must produce a warning or event, and must be tested.
- Panics are reserved for broken invariants in the same crate; anything touching untrusted input must return an error.

## Diagnostics

- `tracing` + `tracing-subscriber` with an env filter (`RUSTAMP_LOG`) and a `--log-level` override; logs go to stderr so stdout stays machine-readable.
- **No logging on the real-time audio path** (output callback, decode loop). Diagnostics there are atomic counters and events.
- Every command failure maps to a documented exit code:

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | runtime failure |
| 2 | usage error (also emitted by the argument parser) |
| 3 | configuration or application directories could not be read or written |
| 4 | audio device error (from Milestone 2) |
| 5 | input file error (from Milestone 2) |

## Naming and structure

- Types and modules describe domain concepts, not layers (`StreamFormat`, `PlayerCommand`, `OutputSink`).
- Keep files focused; split a file when it stops having one clear responsibility.
- Public items are documented (`missing_docs` is on); documentation states behaviour and invariants, not implementation.
- Avoid speculative abstractions: no trait with a single implementation and no second convention for something that already exists.

## Real-time rules (from Milestone 2)

1. No allocation, locking, logging, blocking I/O or syscalls in the output callback beyond the device write.
2. The decode loop preallocates per-session buffers; steady state does not allocate.
3. Control data crosses into the real-time path as atomics or preallocated message slots only.
4. Seek is a coordinated protocol (generation counter → decoder seek → resampler flush → ring flush → counter reset).
5. Underruns insert silence, increment a counter and emit an event; they never panic or block.

## Streaming policy

- `wa-net` reads a live stream over HTTP and reconnects when the connection breaks. The reconnect budget is **five consecutive attempts without progress**: an attempt that delivers bytes clears the budget, so a stream that keeps delivering survives an endless series of outages, while a stream that never delivers gives up after five attempts. The delay between the attempts starts at 100 ms and doubles to two seconds.
- The resume request asks for the bytes the source has received so far (`Range: bytes=<received>-`). A server that honours the range continues the stream; a server that ignores it restarts the stream from its beginning, which repeats the audio the client already holds. The client cannot tell the two apart, so it takes the bytes as they come.
- The buffer of a source holds at most one chunk (`CHUNK_BYTES`): a read fetches only when the buffer is empty.

## `unsafe` policy

- Leaf crates use `#![forbid(unsafe_code)]`.
- `unsafe` is permitted only where an FFI or plugin-loading boundary requires it, in the smallest possible module, with a `// SAFETY:` comment stating the invariant and a test or fuzz target covering the boundary.
- `wa-plugin-host` is the exception: it is the sole plugin-loading crate and calls foreign function pointers through `libloading`. Its `adapters` and `loader` modules carry `#[allow(unsafe_code)]`; every call into plugin code is an `unsafe` block with a `// SAFETY:` comment, and the host owns every buffer and handle.

## Dependency policy

Approved direct dependencies (additions require justification and an ADR note):

| Purpose | Crate |
|---|---|
| Decoding | `symphonia` |
| Audio output | `cpal` |
| Resampling | `rubato` |
| Metadata | `lofty` |
| XML playlists | `roxmltree` |
| Library storage | `rusqlite` (bundled) |
| Configuration | `toml`, `serde`, `directories` |
| Errors | `thiserror` (libraries), `anyhow` (binary) |
| Diagnostics | `tracing`, `tracing-subscriber` |
| CLI | `clap` |
| Concurrency | `rtrb` (single-producer ring), `crossbeam-channel` (bounded channels) |
| Plugin loading | `libloading` |
| Windowing / rendering | `winit`, `softbuffer`, `font8x8`, `png`, `wgpu`, `pollster` |
| Skin archives | `zip` (`.wsz`/`.zip`/`.wal`) |
| Networking | `reqwest` (blocking, default `native-tls` backend) |
| Accessibility | `objc2-app-kit` (macOS only) |
| Testing | `tempfile`, `proptest`, `insta`, `criterion`, `assert_no_alloc`, `cargo-fuzz` |

`reqwest` is used with its default TLS backend, `native-tls`: the platform's
own TLS stack, which on macOS verifies against the trusted roots in the
owner's Keychain, on Linux against the system CA bundle and on Windows
against Schannel. The `rustls-tls` feature is deliberately *not* enabled:
with the default features on, `native-tls` is the backend that is actually
used, so enabling `rustls-tls` as well would only add a second, unused TLS
stack to the binary — and it would be the one with the root set bundled with
`webpki-roots`, not the system's.

`objc2-app-kit` is a macOS-only dependency of `wa-ui`: it reads the "Reduce
motion" accessibility setting through `NSWorkspace`, so the title marquee and
the visualiser stay still when the system asks for reduced motion. It is
declared behind `[target.'cfg(target_os = "macos")'.dependencies]` with the
`NSWorkspace` and `NSAccessibility` features only — the accessor lives in the
`NSAccessibility` module of the crate — so the Windows and Linux builds do not
carry it and the macOS build pulls no other AppKit bindings. Its licence is
`Zlib OR Apache-2.0 OR MIT`, all of which the allow list of `deny.toml` already
covers, and the binding itself needs no `unsafe` in this crate. The setting
is read once at startup, so changing it needs a restart.

`tracing` is a direct dependency of `wa-ui` as well as of `wa-app`: the host
reports what the window backend does — which adapter was chosen, whether it
can present to the window, whether a frame reached the screen — and a
watchdog thread reports a stalled application. The diagnostics belong to the
crate that owns the windows, and `tracing` is already on the approved list,
so nothing new is pulled in. The messages are not localised: they are
diagnostics for the developer, like the GPU errors the host printed on
standard error before.

The fuzz targets live in `fuzz/`, a separate workspace that the root manifest
excludes. The crate takes path dependencies on the workspace crates and needs
a nightly compiler to build, because the libFuzzer runtime does; linting it
works on stable, so the stable toolchain the repository pins lints it and only
the fuzzing job installs nightly. Its seed corpora are checked in under
`fuzz/corpus/<target>/` and are generated by `scripts/gen-fuzz-seeds.sh`; the
fuzzer's own new inputs are ignored by git. The CI job runs each target for
60000 runs and a crash fails the build. The only dependency the fuzz crate
adds is `libfuzzer-sys`, the libFuzzer binding; it carries the NCSA licence
alongside MIT/Apache-2.0, and `fuzz/deny.toml` is the policy that covers it.

The fuzz build turns the integer overflow checks off for one dependency only:
symphonia 0.6.1 overflows the block-alignment product in its RIFF `fmt ` chunk
reader (pdeljanov/Symphonia#657), which panics on a malformed header. The
checks stay on for every crate under test. Remove the per-package override in
`fuzz/Cargo.toml` once symphonia ships the fix.

`assert_no_alloc` is a dev-dependency of `wa-audio` and `wa-output-cpal`. It installs a
global allocator that aborts the process on any allocation made while an assertion is
active, so the real-time path is proved allocation-free over the shipped code: the
callback body of `wa-output-cpal` and the ring pull that feeds it.

`criterion` is a dev-dependency of `wa-codec` and `wa-audio`; it is the harness of the
three benchmarks (`decode/<format>`, `resample/44100_to_48000` and
`callback/ring_pop`). Its licence is `MIT OR Apache-2.0`, which the licence allow list
of `deny.toml` already covers, and it is a dev-dependency only, so it is not part of any
shipped artefact. The plotting and parallelism features are left off: the benchmarks do
not plot and are single-threaded. The benchmark job of the CI workflow runs each
benchmark on its own with `--save-baseline ci`, compares the run against the baseline
stored by the last successful run on `main` and fails on a change past ten per cent; a
run without a stored baseline establishes the baseline instead of comparing against one.

`wgpu` is a dev-dependency of `wa-ui` with the `noop` feature enabled. The noop backend
is a stub that implements buffers for real but has no surface support, so it can host a
device and a queue without a GPU. It lets a test run a genuine `Queue::write_buffer`
against wgpu's own validation, which is what caught the vertex buffer being created
without `COPY_DST` (ADR-0015): a test that only asserted on a usage-flag constant
would have passed while the application failed at runtime. The feature is dev-only, so
the shipped binary does not carry it, and it adds no new dependency — `wgpu-hal` and
`smallvec` are already unconditional dependencies of `wgpu` off wasm — so the lock file
is unchanged.

Policy checks: `deny.toml` (licences, advisories, duplicate versions, unknown sources). The dependency-policy and MSRV CI jobs block the merge; neither has run on a remote yet (the owner has not created the remote), so the declared MSRV (1.89) is unverified — it has never actually built this dependency set — and the first CI run is what settles it. The dependency policy itself *is* verified locally: `cargo-deny` v0.22.3 is installed and `cargo deny --locked check` is green (advisories, bans, licences, sources) for the root workspace; the fuzz workspace is checked the same way with `cargo deny --manifest-path fuzz/Cargo.toml --locked check`, since it is a separate workspace with its own lock file and its own policy in `fuzz/deny.toml`; see `docs/project-status.md`.

New dependencies added in M8, with their scope: `assert_no_alloc` (dev-dependency only, the allocation proof), `criterion` (dev-dependency only, the benchmarks), `objc2-app-kit` (macOS-only runtime dependency of `wa-ui`, the accessibility binding), `cargo-fuzz` (CI-only tooling; the fuzz crate adds `libfuzzer-sys`), and `cargo-deny` (CI-only tooling, not a Rust dependency of any crate).

The licence policy is part of `deny.toml`. The project is private and unlicensed
(`packaging/NOTICE.md`), so the local crates are unpublished and are exempt from the
licence check; the allow list covers the third-party licences the build may carry.

## Documentation policy

- Documentation describes verified behaviour. Planned work is labelled as planned.
- The feature matrix, project status and ADRs are updated in the same change that alters behaviour or scope.
- User-visible CLI behaviour (flags, exit codes, output format) is documented where users will look: `--help` and `README.md`.
