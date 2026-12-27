# Initial Engineering Assessment

**Date:** 2026-12-20 · **Upstream:** `alexfreud/winamp` `community` @ `0954e03b` · **Rewrite root:** `../winamp-rs` (separate repository, upstream untouched)

Companion documents: [current-state.md](current-state.md) · [component-inventory.md](component-inventory.md) · [feature-matrix.md](../compatibility/feature-matrix.md) · [migration-roadmap.md](migration-roadmap.md) · [ADRs](adr/)

## 1. Executive summary

The upstream tree is the complete Winamp 5.x desktop client: 150 buildable projects, ~1.56 M lines outside vendored dependencies, two UI generations (classic GDI skins and the portable Wasabi XML skin toolkit), two plugin generations (classic C ABI and Wasabi/Agave services), a custom database engine, video playback, CD burning, portable-device sync, an embedded browser, and online services. It builds only with Visual Studio 2019 plus pinned proprietary SDKs (Intel IPP 6.1.1.035, DirectX 9 SDK) and has **no tests and no CI**.

Three findings shape the rewrite:

1. **The audio pipeline is decoder-driven push, not a central mixer.** Each input plugin owns a decode thread and pushes PCM into an output plugin through a byte-oriented backpressure API (`Out_Module::Write`/`CanWrite`, ≤8192 bytes per call), while the application injects DSP, EQ and visualization callbacks into the input plugin (`In_Module::dsp_dosamples`, `EQSet`, `SAAddPCMData`). Crossfade and gapless live in *one* output plugin (`out_ds`), and sample-rate conversion is delegated to Windows ACM. A Rust engine must invert this: the **engine owns the decode loop, the mixer, the resampler and the clock**, and codecs/outputs become replaceable implementations behind traits. That inversion is what makes gapless, crossfade, speed control and device recovery implementable at all.
2. **Skin compatibility is achievable for classic skins and only partially for modern ones.** Classic `.wsz` skins are BMP sprite sheets plus two text files — fully reimplementable, with `Src/Winamp/draw*.cpp` as the geometry reference. Modern skins are `WasabiXML` documents plus **Maki scripts** (`.m` sources and compiled `.maki` bytecode) executed by a custom VM bound to ~90 widget classes; faithful support means writing a Maki VM. Recommendation: full classic fidelity, a documented subset of modern skins, Maki out of scope.
3. **Classic plugin binary compatibility is a Windows-only, 32-bit-host problem.** The classic ABI is `__cdecl` structs of function pointers plus `HWND`-based IPC (`WM_WA_IPC`). It cannot be loaded into a 64-bit Rust process on any platform other than Windows, and only via a dedicated 32-bit host process. Recommendation: design a first-class native plugin API now, treat legacy compatibility as a separately-scoped bridge with a feasibility study before any promise.

The rewrite targets a **pure-Rust core with a headless-first architecture**: audio engine, player core, playlist, library and codecs are all testable without a window or an audio device, and the GUI (M4) is a consumer of the same command/event channel the CLI uses. This is what makes the required vertical slice verifiable in CI on three platforms.

## 2. Proposed Rust architecture

### 2.1 Workspace layout

```
winamp-rs/
├── Cargo.toml                 # workspace: members, shared deps, lints, rust-version
├── rust-toolchain.toml        # pinned toolchain for reproducible CI
├── deny.toml                  # licence + advisory policy
├── crates/
│   ├── wa-core/               # leaf: ids, time, PCM types, events, shared error traits
│   ├── wa-config/             # config schema, TOML load/save, winamp.ini import, paths
│   ├── wa-codec/              # Decoder trait + symphonia backends + probing
│   ├── wa-metadata/           # tags + artwork (lofty)
│   ├── wa-dsp/                # DSP stages, 10-band EQ, replay gain, analysis taps (realfft)
│   ├── wa-audio/              # engine: decode thread, ring buffer, resampler, mixer, clock, OutputSink
│   ├── wa-output-cpal/        # cpal implementation of OutputSink
│   ├── wa-playlist/           # model, operations, importers/exporters
│   ├── wa-library/            # SQLite media library, indexing, search
│   ├── wa-player/             # transport state machine, queue, command/event channels
│   ├── wa-plugin-api/         # leaf, zero-dependency C ABI vtables
│   ├── wa-plugin-host/        # loader, registry, version negotiation, safe mode
│   ├── wa-skin/               # classic skin archives, sprites, bitmap fonts, layout data
│   ├── wa-ui/                 # winit + wgpu renderer, classic window layout, widgets
│   ├── wa-net/                # HTTP streaming sources
│   └── wa-app/                # binary: wiring, CLI (now) and GUI (later)
├── docs/                      # this documentation tree
├── tests/fixtures/            # committed, tiny, deterministic audio/skin/playlist fixtures
└── scripts/                   # fixture generation and maintenance helpers
```

### 2.2 Crate boundaries and dependency rules

Boundaries exist to (a) keep the real-time path free of UI and IO concerns, (b) keep the plugin ABI dependency-free, and (c) make each subsystem testable in isolation. Rules are enforced by review and by `cargo tree` checks in CI:

| Rule | Rationale |
|---|---|
| `wa-core` and `wa-plugin-api` depend on nothing but `std` (plus `serde` derive in `wa-core`) | Plugin authors must not inherit our dependency graph; core types must be cheap to depend on |
| Only `wa-output-cpal` may depend on `cpal`; only `wa-ui` may depend on `winit`/`wgpu`; only `wa-net` may depend on `tokio`/`reqwest` | Platform and IO concerns stay at the edges; headless tests never link a window system |
| `wa-audio` defines `OutputSink`; implementations live in separate crates | Additional backends (PipeWire-native, ASIO, loopback, null) plug in without touching the engine |
| `wa-codec` knows nothing about output, playlists or the player | Codecs can be added, fuzzed and benchmarked independently |
| `wa-player` talks to subsystems through traits and channels, never through concrete IO types | The CLI and the GUI exercise identical behaviour |
| No crate may log from the real-time path; diagnostics use counters and events | Logging in the callback causes dropouts |

Merging crates is acceptable when a boundary stops paying for itself (criteria: no independent test story, no dependency isolation, no reuse). Splitting is preferred when a crate gains a heavy or platform-specific dependency.

### 2.3 Threading and real-time model

```mermaid
flowchart LR
  ui["UI thread<br/>(wa-ui)"] -->|"PlayerCommand (bounded MPSC)"| coord["Coordinator thread<br/>(wa-player state machine)"]
  cli["CLI / scripts"] --> coord
  coord -->|"EngineControl (atomics + channel)"| dec["Decode thread<br/>(wa-audio)"]
  dec -->|"SPSC ring buffer<br/>preallocated"| rt["Output callback<br/>(cpal real-time thread)"]
  dec -->|"PlayerEvent (bounded MPSC)"| coord
  rt -->|"counters / events only"| coord
  coord -->|"PlayerEvent broadcast"| ui
  dec --- codec["wa-codec decoders"]
  dec --- dsp["wa-dsp chain"]
  rt --- sink["wa-output-cpal / NullSink"]
```

**Real-time rules (enforced from M2):**
1. The output callback performs no allocation, no locking, no logging, no blocking IO, no syscalls beyond the device write. It reads from a preallocated SPSC ring buffer; on underrun it writes silence and increments an atomic counter.
2. The decode thread preallocates its working buffers per session; steady-state decoding must not allocate. Decoder and resampler objects are created before streaming starts.
3. Control data crosses into the real-time path only as atomics (volume, pan, pause flag, seek generation) or as a preallocated message slot consumed by the callback; never as a mutex.
4. Seek is a coordinated operation: coordinator increments a seek generation, the decode thread seeks the decoder, flushes the resampler, and marks the ring buffer for a flush; the callback drops stale audio and resets its frame counter.
5. Position is derived from frames actually consumed by the device plus a seek base, with device latency compensation where the backend reports it.
6. UI and library work never run on the decode or callback threads; long operations (indexing, skin loading) run on worker threads and report progress as events.

### 2.4 Key interfaces (signatures only)

```rust
// wa-codec
pub trait Decoder: Send {
    fn format(&self) -> &StreamFormat;              // sample rate, channels, bit depth, exact frames
    fn read(&mut self, out: &mut [f32]) -> Result<usize, CodecError>;  // interleaved frames; 0 = EOF
    fn seek(&mut self, frame: u64, mode: SeekMode) -> Result<u64, CodecError>;
}

// wa-audio
pub trait OutputSink: Send {
    fn open(&mut self, cfg: StreamConfig) -> Result<(), OutputError>;
    fn start(&mut self, ring: Arc<RingProducer>) -> Result<(), OutputError>;  // callback pulls from ring
    fn stop(&mut self) -> Result<(), OutputError>;
    fn latency_frames(&self) -> u64;
}

// wa-dsp
pub trait DspStage: Send {
    fn process(&mut self, buf: &mut AudioBuffer, max_out_frames: usize) -> usize; // host-owned buffers
}

// wa-player
pub enum PlayerCommand { Play, Pause, Stop, Seek(Duration), Next, Previous, SetVolume(f32), ... }
pub enum PlayerEvent { StateChanged(..), Position(Duration), TrackStarted(..), Underrun, DeviceLost, Error(..) }
```

The DSP contract deliberately preserves the classic constraint that a stage may return between ½× and 2× the input sample count (`DSP.H`), so host buffers can be sized once.

## 3. Technology and dependency recommendations

Versions verified against crates.io on 2026-12-20 (latest stable, MSRV in parentheses where published).

| Concern | Choice | Why | Alternatives rejected | Trade-offs / risk |
|---|---|---|---|---|
| Language/edition | Rust 2024, `rust-version = "1.89"` | Matches the highest MSRV among chosen deps (lofty, rusqlite 1.89) | Older editions; pinning lower MSRV | Transitive deps can raise MSRV; mitigate with `cargo update` discipline + CI check |
| Decoding | **symphonia 0.6.1** (1.85) | Pure Rust, no FFI, no unsafe surface in our code, covers MP3/WAV/FLAC/Ogg/AAC/ALAC/ADPCM + MP4/MKV/AIFF containers, gapless flags, accurate seek | FFI to mpg123/libFLAC/libvorbis (more formats, C toolchain, cross-compile pain); `rodio` (hides the pipeline we must own) | No Opus/WavPack/APE/MPC; MP3 gapless behaviour must be verified against LAME fixtures (M7) |
| Output | **cpal 0.18.2** (1.85) | Pure Rust; WASAPI/CoreAudio/ALSA plus feature-gated PulseAudio, PipeWire, JACK, ASIO; `realtime` feature raises callback thread priority; custom host/device traits enable our `NullSink` | `portaudio` (FFI); direct `alsa`/`libpulse`; `kira`/`rodio` (too high-level) | Buffer-size control differs per host; PipeWire/PulseAudio paths need Linux CI coverage; ASIO needs its SDK |
| Resampling | **rubato 5.1.1** (1.87) | Pure Rust, high-quality sinc + FFT resamplers, supports preallocated buffers and fixed-ratio streaming | `samplerate` (FFI); hand-rolled polyphase | Must be driven with preallocated buffers to stay allocation-free; ratio changes need a rebuild path |
| Metadata | **lofty 0.26.0** (1.89) | One API for ID3v1/v2, APEv2, Vorbis comments, MP4 ilst, RIFF INFO, artwork; read **and** write | `id3` + `mp4ameta` + `ogg` (fragmented); symphonia metadata (read-only, partial); `taglib` (FFI) | Heavier dependency; format quirks documented per module |
| Library storage | **rusqlite 0.44** (1.89), `bundled` | Mature, transactional, indexed, FTS5 for search; single file; migrations are plain SQL | `redb`/`sled` (less query power; sled unmaintained); custom NDE-like store | Bundled SQLite adds a C build step and ~1–2 MB; acceptable for reproducible cross-platform builds |
| Config | **toml 1.2 + serde + directories 6** | Human-editable, serde-native, platform-correct paths | `figment`/`config` (extra abstraction); INI (mirrors `winamp.ini` but weaker typing) | TOML ≠ INI, so a dedicated `winamp.ini` importer is required (M3) |
| Errors | **thiserror 2** in libraries, **anyhow 1** at the binary boundary | Typed, matchable errors in libraries; ergonomic context at the edge | `eyre`/`color-eyre`; hand-rolled enums | Keep error enums small and stable; they are part of the public API |
| Logging/diagnostics | **tracing 0.1 + tracing-subscriber 0.3** | Per-target filtering, spans, structured fields; env-filter for support bundles | `log` + `env_logger` (less structure) | Must never be used on the RT path; use counters/events there |
| Plugin ABI | Hand-written `#[repr(C)]` vtables + **libloading 0.9** (1.88) | Explicit, versioned, language-agnostic; no macro machinery; ABI breakage is visible in code | `abi_stable` (last release 2023, heavy derive model); WASM/wasmtime (great sandbox, poor fit for RT DSP and native rendering) | We own ABI evolution; needs strict size/version checks and fuzzing of malformed vtables |
| UI | **winit 0.30 + wgpu 31** + custom retained scene graph; **cosmic-text 0.19** for TTF; bitmap-font path for classic skins | Only combination that is pure Rust *and* supports pixel-exact skinned windows, per-pixel alpha and multiple docked windows | `egui` (fast, but immediate-mode layout fights skinned pixel-exact UI); Slint (weak skin fidelity); Tauri/webview (violates "completely Rust"); Qt via cxx-qt (C++ dependency) | Largest engineering cost in the project (M4–M5); wgpu backend differences on Wayland/older GPUs need fallbacks |
| Networking | **tokio 1.54 + reqwest** | Streaming HTTP with timeouts, redirects, TLS; confined to `wa-net` | `ureq` (blocking, simpler but awkward for streaming + reconnect) | Async runtime weight; audio path stays synchronous |
| Testing | `cargo test` + **proptest 1.12** (parsers, playlist ops) + **insta 1.49** (import snapshots) + **criterion 0.5** (benchmarks) + **assert_no_alloc 1.1** (RT proof) + `cargo-fuzz` (nightly) | Deterministic, device-free tests; explicit no-allocation proof; fuzzing for untrusted parsers | Mock-only audio tests (miss real decoder behaviour); device-dependent tests in CI (flaky) | Fixtures must be committed and tiny; fuzzing needs nightly in a separate job |
| Concurrency primitives | `std::sync` + atomics; `crossbeam-channel` 0.5 where bounded MPSC is needed | Avoids lock-heavy dependencies; keeps RT path lock-free | `parking_lot` (fine, but unnecessary; 0.13 raises MSRV to 1.95) | More manual care around lock ordering |

**Deliberately avoided:** any C/C++ audio library, any GUI toolkit with a non-Rust runtime, any dependency that forces `unsafe` in our crates beyond the plugin-loading boundary, and any crate whose maintenance is dormant.

## 4. Cross-platform strategy

| Platform | Audio | Windowing | Integration | Packaging |
|---|---|---|---|---|
| Windows | cpal WASAPI (default), ASIO (feature) | winit (Win32), per-pixel alpha windows | SMTC + media keys, file associations, tray | MSI (WiX) or NSIS installer; portable zip |
| Linux | cpal ALSA (default), PipeWire, PulseAudio, JACK (features) | winit (Wayland + X11) | MPRIS (D-Bus), media keys, tray via StatusNotifier | AppImage + Flatpak; distro packages (deb/rpm); **Nix flake** for NixOS |
| macOS | cpal CoreAudio | winit (Cocoa) | Now Playing / MediaRemote, menu-bar item | `.app` bundle, signed + notarized `.dmg` |

**Rules**
- All platform-specific behaviour lives behind traits in `wa-core`/`wa-platform` with `cfg`-gated implementations; no `#[cfg(windows)]` in engine, codec, playlist or library code.
- CI builds and tests all three platforms on every commit; audio tests use `NullSink` so no device is required. Device smoke tests run only where a runner exposes an audio device (optional self-hosted job).
- Linux audio host selection is explicit in config (default: ALSA with PipeWire compatibility; PipeWire host when the `pipewire` feature is enabled).
- Paths, config locations and line endings follow platform conventions via `directories` and explicit UTF-8 handling; playlist importers accept BOMs and CRLF.

## 5. Plugin compatibility strategy

**Tier 1 — native plugin API (M6, committed).** `wa-plugin-api` defines versioned `#[repr(C)]` vtables for input, output, DSP, visualization and general-purpose plugins, plus a host-services vtable (logging, config, events, scheduler). Rules:
- ABI version + `struct_size` on every table; the host rejects unknown versions or sizes with a clear error instead of calling through a bad pointer.
- Host owns all audio buffers; plugins return counts. No cross-allocator frees; strings are UTF-8 `(ptr, len)` pairs with documented lifetime (plugin-static or host-provided buffers).
- DSP/vis plugins run in-process (real-time); input/output plugins may run out-of-process in a "safe" mode so a crash cannot take down playback. The safe-mode allowlist gates the *loading* of a plugin: it names plugin files (without the extension), because that is the only name the host knows before it opens the library — unlike Winamp's `Out.cpp`, which whitelists the module ids a plugin declares.
- Discovery mirrors Winamp's conventions where sensible (`plugins/<category>/`, filename prefixes) so users' existing plugin folders remain meaningful.

**Tier 2 — legacy Winamp plugin bridge (study in M6, implementation stretch in M8).** Feasibility depends on facts verified in the upstream tree: classic plugins are `__cdecl` DLLs exporting one getter per category; they receive an `HWND` and use `SendMessage(WM_WA_IPC)` for host services; many are 32-bit only. A bridge therefore requires a **separate 32-bit Windows host process** that owns a real (hidden) message-only window, emulates the `WM_WA_IPC` subset, loads the plugin, and exchanges PCM and control messages with the Rust host over shared memory and named pipes. Plugins that depend on Wasabi services (`gen_*`, `ml_*`) are explicitly out of scope. **No binary-compatibility promise is made until this is prototyped and tested against real plugins.**

**Tier 3 — sandboxed extensions (future, optional).** WASM components for non-real-time general plugins, if demand appears; not part of the committed plan.

## 6. Skin strategy (summary)

Full classic-skin fidelity (`.wsz`/`.zip`/`.wal`, BMP sprites, `pledit.txt`, `viscolor.txt`, bitmap fonts, region masks) with `Src/Winamp/draw*.cpp` as geometry reference; our own default skin ships in the same format. Modern `WasabiXML` skins get a documented subset (element model, static layout, images, colours, fonts) — full fidelity is blocked by the Maki VM, which is out of scope. See [ADR-0011](adr/0011-skin-format-support.md).

## 7. Risks and unknowns

| # | Risk / unknown | Impact | Likelihood | Mitigation |
|---|---|---|---|---|
| 1 | **Licence/trademark**: WCL forbids distributing modified versions and forking; trademarks unlicensed | Legal exposure if the rewrite is published or reuses upstream assets | Medium | Clean-room implementation (no upstream code, no upstream skin/bitmap assets), private development only, rename crates/binary before any distribution; documented in ADR-0001 |
| 2 | Symphonia MP3 gapless correctness (LAME delay/padding) | Audible gaps or doubled samples at track boundaries | Medium | Verify with LAME-encoded fixtures and decoded reference PCM in M7; fall back to explicit trimming from parsed LAME headers if needed |
| 3 | Pure-Rust codec gaps (Opus, WavPack, tracker modules) | Missing formats users expect | High | Explicit compatibility matrix; decide FFI vs defer per format with an ADR; never silently drop support |
| 4 | UI engine effort (custom winit+wgpu skin renderer) | Schedule risk on M4/M5 | High | Headless-first core means UI slippage does not block audio milestones; ship CLI/headless capability early; consider egui for non-skin dialogs if needed |
| 5 | Real-time behaviour differences across hosts (ALSA vs PipeWire vs WASAPI) | Dropouts, latency surprises | Medium | `realtime` thread priority, conservative buffer targets, underrun telemetry, per-host integration tests on Linux/Windows runners |
| 6 | Legacy plugin bridge scope | Large, Windows-only, possibly unachievable for service-dependent plugins | High | Study first with go/no-go; keep Tier 1 API independent of it |
| 7 | Modern skin + Maki fidelity | "Winamp Modern" look not reproducible | Certain | Document the subset; provide our own modern-style skin; Maki explicitly out of scope |
| 8 | Media library migration from NDE | Users lose library data | Medium | New SQLite schema; optionally import playlists/INI; NDE import only if the format is reverse-engineered safely (currently out of scope) |
| 9 | Dependency MSRV creep / supply chain | Build breakage, security | Medium | `rust-version` pin, `deny.toml`, minimal dependency set, periodic `cargo update` review |
| 10 | Time-stretch quality (WSOLA) | Artifacts at extreme speeds | Medium | Bound the speed range, add artifact tests, ship as optional feature |
| 11 | Fixture provenance | Tests depending on unavailable tools | Low | Commit tiny generated fixtures; document generation scripts; keep fixtures licence-clean (synthesized audio) |
| 12 | Two UI generations in upstream (classic + Wasabi) create ambiguity about "the" Winamp look | Design churn | Medium | Target the classic look as the default, modern as an optional theme; documented in ADR-0011 |

## 8. Initial task breakdown (M1 → M2)

Ordered; each task ends with an independently testable deliverable. Dependencies in parentheses.

**M1 — Rust foundation**
1. Workspace scaffold: root `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`, `deny.toml`, workspace lints, member crates with `lib.rs`/`main.rs` stubs. *(none)*
2. `wa-core`: ids, duration/position types, PCM frame/buffer types, `PlayerEvent`/`PlayerCommand` enums, shared error trait; unit tests. *(1)*
3. `wa-config`: schema, TOML load/save with unknown-key preservation, platform paths, corrupt-file errors; round-trip tests. *(2)*
4. Diagnostics: `tracing` setup in `wa-app`, env filter, `--log-level`, no-logging-on-RT-path convention documented. *(1)*
5. `wa-app` skeleton: `version`, `config path`, `doctor` subcommands; exit codes; integration test. *(3,4)*
6. CI workflow: fmt/clippy/check/test matrix (Linux, macOS, Windows) + dependency policy job. *(1)*
7. Docs: `README.md`, `CONTRIBUTING.md`, `docs/development/conventions.md`, `docs/testing/strategy.md`. *(1)*

**M2 — Audio playback (vertical slice)**
8. Fixture generation script + committed fixtures (WAV, FLAC, Ogg, MP3, M4A; malformed variants). *(1)*
9. `wa-codec`: `Decoder` trait, symphonia probe/open/read/seek, `StreamFormat` with exact frame counts, error taxonomy; unit tests per format. *(2,8)*
10. `wa-audio` ring buffer + `OutputSink` trait + `NullSink`; underrun semantics; tests. *(2)*
11. `wa-audio` decode thread + engine: session lifecycle, position clock, pause, stop, seek protocol, volume/pan; integration tests with `NullSink`. *(9,10)*
12. Resampling stage (`rubato`) with preallocated buffers; ratio tests; no-allocation check. *(11)*
13. `wa-output-cpal`: device enumeration, stream open/start/stop, error callback → engine event; tests that skip when no device. *(10)*
14. `wa-playlist`: model, add/remove/move/sort/reverse/shuffle, M3U/M3U8/PLS import+export, directory scan; property tests. *(2)*
15. `wa-player`: state machine, command/event channels, playlist integration, next/previous, error propagation; integration tests. *(11,14)*
16. `wa-app` CLI: `play`, `pause`, `resume`, `stop`, `seek`, `next`, `prev`, `status`, `playlist add/list/save/load`, `devices`; typed errors and exit codes. *(13,15)*
17. Audio regression suite: decode exactness, seek accuracy, pause silence, underrun recovery, malformed inputs, no-device path. *(16)*
18. M2 documentation pass: update feature matrix, status, ADRs for anything decided during implementation. *(17)*

## 9. Definition of "first implementation milestone complete"

M1 is complete when the workspace builds, lints and tests green on all three platforms and `wa-app` runs with configuration and diagnostics. M2 is complete when every item in the roadmap's M2 acceptance list is verified by an automated test or a recorded manual check — including decoding to PCM, output to a device, play/pause, position/seek, basic controls, an initial playlist, and useful error reporting — with the audio regression suite green in CI.
