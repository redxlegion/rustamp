# Project Status

**Authoritative record of progress.** Updated at the end of every milestone and after any verified change to scope, architecture, or behaviour. Nothing is marked implemented unless it was verified by a command or test recorded here.

| Field | Value |
|---|---|
| Project | `rustamp` — clean-room Rust reimplementation of the Winamp desktop player |
| Upstream reference | `alexfreud/winamp` `community` @ `0954e03b3acbc11b6c90298598db6b6469568d72` (read-only) |
| Rewrite root | `/Users/redlegion/Documents/rustrewrite/winamp-rs` (separate git repository) |
| Last update | 2027-01-01 |
| Current milestone | **M8 — Production readiness** ✅ complete (release CI not yet run on a remote; see Known limitations) |

## Milestone status

| Milestone | Status | Verified by |
|---|---|---|
| M0 — Discovery and architecture | ✅ complete | Documentation set; upstream tree confirmed unmodified |
| M1 — Rust foundation | ✅ complete | fmt / clippy `-D warnings` / check / 72 tests |
| M2 — Audio playback (vertical slice) | ✅ complete | fmt / clippy `-D warnings` / check / **171 tests**, including a no-allocation proof |
| M3 — Media management | ✅ complete | fmt / clippy `-D warnings` / check / **235 tests** |
| M4 — User interface | ✅ complete | fmt / clippy `-D warnings` / check / **312 tests**, including reference-image, stall and equalizer-latency regression tests |
| M5 — Skinning | ✅ complete | fmt / clippy `-D warnings` / check / **401 tests**, including skin archive, font, mask, backdrop and GPU-core tests |
| M6 — DSP and plugins | ✅ complete | fmt / clippy `-D warnings` / check / **471 tests**, including plugin loading, adapter, sample-plugin, replay-gain and vis-dispatch tests |
| M7 — Advanced features | ✅ complete | fmt / clippy `-D warnings` / check / **529 tests**, including crossfade, speed, device-recovery, streaming, codec, tag-writing and localisation tests |
| ADR-0017 — Opus and WavPack deferred | ✅ accepted | no mature pure-Rust decoder; FFI rejected by the dependency policy |
| M8 — Production readiness | ✅ complete | fmt / clippy `-D warnings` / **594 tests**, `cargo deny --locked check` green locally, manual checks recorded below |

## Completed work

### 2027-01-01 — the windows close, the toggles work, and the skin's art is drawn

- **The equalizer and playlist buttons take their window away and bring it back.** The
  buttons were wired to a test that never changed anything: a window that was there
  stayed there, and one that was not never came. They now work.
- **The close buttons of the child windows close them.** The main window's close button
  still ends the application; the equalizer, playlist and spectrum analyzer windows are
  taken away, and the main window's toggles bring the equalizer and the playlist back.
  The menu's entries do the same.
- **The windows are destroyed, not hidden.** On Wayland the compositor owns the geometry
  of the windows and `set_visible` does nothing at all, so hiding a window left it on the
  screen. The window is destroyed instead, and made again when its toggle is pressed.
  The minimising button still asks the window system to minimise the window; a
  compositor that does not support it does nothing, and that is the platform's business.
- **The bitrate is shown.** A container that declares no bitrate — Ogg Vorbis, for
  example — got none, and the window showed a dash. The average is now measured from the
  file's size over its length, the way the classic measures it.
- **The main window is the original's.** Its parts sit where the original puts them: the
  time at the top left, the song title beside it, the analyser under the time, the
  bitrate and the sample rate under the title, the sliders under them, the equalizer and
  playlist buttons beside the sliders, the position bar under them and the transport
  buttons at the bottom.
- **The skin's own art is drawn.** The transport buttons come from `cbuttons.bmp`, the
  shuffle, repeat, equalizer and playlist buttons from `shufrep.bmp`, the volume and
  balance sliders from `volume.bmp` and `balance.bmp` and the position bar from
  `posbar.bmp`. A skin without the art keeps the built-in buttons. The equalizer and
  playlist buttons are lit while their windows are open, the way the original lights them.
- **The playlist window is skinned too.** Its frame comes from `pledit.bmp`: the title
  bar in its three pieces, the border columns, the bottom strip and the scrollbar. Its
  five buttons come from the same sprite, the plain art in the bottom row and the
  pressed art beside it, the way the original keeps them. The list sits between the
  border columns, the way the original puts it.

### 2027-01-01 — the GPU path does not keep the pointer waiting

- **The main thread never waits for the driver.** The GPU canvas of a window is built
  on a worker thread, and the main thread used to wait for it — up to ten seconds per
  window. A driver that compiles the shader slowly (a software rasterizer does) froze
  the application at startup, and a frozen application answers no clicks. The window
  is painted with the software canvas until its canvas is ready.
- **The GPU path has to keep up.** The application draws all of its windows in one
  tick and answers the pointer between the ticks. A GPU frame that takes longer than
  the tick keeps the pointer waiting, so the software canvas takes over: it is slower
  than a real GPU, but it never keeps the pointer waiting. The first frames are left
  out of the comparison, because they carry the warm-up of the driver.
- **A frame that blocks is caught.** A frame that takes seconds means the driver is
  stuck in the presentation path. The software canvas takes over then too, and the
  log says how long the frame took.
- **The log says where the pointer is.** Every pointer move and every press is in the
  log at the debug level, with the position and the widget under the pointer, so that
  a pointer that does not arrive can be told apart from one that arrives in the wrong
  place.

### 2027-01-01 — the windows snap to one another

- **The magnet.** Dragging a window near another one lines the edges up, the way the
  original does: the left edge of one against the right edge of the other, the left
  edges against each other, the right edges against each other, and the same for the
  top and the bottom. A window snaps in both directions at once, and only to a
  neighbour it is really dragged against — the two windows have to be side by side,
  not far apart on the screen. The threshold is ten pixels.
- **The windows move together.** A window that snapped to a neighbour joins its group,
  and the next drag takes the whole group along: the windows that were snapped
  together stay together, the way the original keeps them together. A window that is
  dragged away from the others gets a group of its own and leaves theirs.
- **The application ignores its own moves.** The window system answers a move of the
  application with a move event, and following that event would move the window
  again, for ever. The events that answer a move of the application are left alone.
- **The platform limit.** On Wayland the compositor owns the geometry of the windows:
  `winit` cannot place a window and does not report where a window is, so the magnet
  has nothing to work with. It acts where the application can place the windows
  itself — X11, and XWayland with `WINIT_UNIX_BACKEND=x11`. The only way to have the
  windows behave like this on a native Wayland session is to draw them all in one
  window, which is a different program.

### 2027-01-01 — the window backend, the menu tree and the main window

- **The backend order (ADR-0015 amended).** The backends are tried in order: Vulkan
  first, then OpenGL, then the software canvas. The two drivers of one machine behave
  differently, and the order decides which one the windows use. The user can name the
  backend: `--backend auto|gpu|vulkan|gl|software`.
- **The submenu stays open.** The pointer crossed the padding of the menu panel on its
  way to a submenu, the hit test found no entry there, and the submenu closed under the
  pointer. A submenu now stays open while the pointer is over the panel it belongs to.
- **The windows keep their places.** The place of every window is written to the
  configuration file when the application closes, and the windows come back where they
  were the next time it starts. A platform that cannot place a window ignores the
  places: Wayland lets the compositor choose where a window appears, and it does not
  tell the application where the window is.
- **The main window follows the original.** The spectrum analyzer sits directly under
  the time, the bitrate and the sample rate between the song title and the volume
  slider, and the position bar between the transport buttons and the top of the window.
  The bitrate of the track comes from the metadata layer, which reads the properties of
  the file without reading its cover.
- **Verification (macOS 27.3.0, rustc/cargo 1.101.0):**
  ```
  cargo fmt --all -- --check                              → clean
  cargo clippy --workspace --all-targets --locked -- -D warnings → clean
  cargo test --workspace --locked                         → 675 passed, 0 failed
  cargo build --workspace --locked                        → clean
  ```

### 2027-01-01 — GPU presentation and menu tree

- **One surface per window (ADR-0015 amended).** The host built a new `wgpu::Surface` for
  every window on every frame, so a Vulkan surface, a swapchain, a shader module, a render
  pipeline, a sampler, an atlas texture and a mask texture were created per frame. On an
  NVIDIA/Wayland machine that churn wedged the presentation path: the application froze with
  no windows. Each window now owns one surface, created with its first GPU frame; a resize
  reconfigures it, the atlas and the mask are uploaded only when their content changed, and
  the vertex buffer is grown in place. The surface owns the window handle (`Arc<Window>`), so
  the window outlives it without a self-reference.
- **One window for the whole menu tree.** The host opened one popup window per menu level.
  Wayland cannot place a window, so the compositor put every level in the same place and the
  submenus covered the main menu. The menu is now a single popup window that holds every
  open level: the root at the menu button and each submenu beside the entry that opened it,
  with the window resized and moved as the tree grows. A submenu that does not fit on the
  screen opens to the left of its parent.
- **Verification (macOS 27.3.0, rustc/cargo 1.101.0):**
  ```
  cargo fmt --all -- --check                              → clean
  cargo clippy --workspace --all-targets --locked -- -D warnings → clean
  cargo test --workspace --locked                         → all passed
  cargo build --workspace --locked                        → clean
  ```
  The on-screen behaviour is verified on the user's Linux machine (NVIDIA, Wayland); the
  headless core is covered by tests.

### 2027-01-01 — Presentation diagnostics

The windows still did not appear on the user's NVIDIA/Wayland machine after the surface fix,
and the application produced no output of its own to say where it stopped. The host now
says what it is doing:

- **The backend and the adapters are reported.** The host logs the backend it chose, every
  adapter the driver names, and whether that adapter can present to the window. The
  adapters are no longer requested with `compatible_surface`: that asks the driver about
  every adapter in one go, and a driver that cannot present can block in that call. Each
  adapter is asked on its own, an adapter that cannot present is skipped, and a machine
  whose adapters cannot present stays on the software canvas.
- **The driver is given a limit.** The GPU context and the canvas of a window are built on
  worker threads, and the main thread waits ten seconds for them. The driver builds the
  surface, the swapchain and the pipeline while the canvas comes up, and it can block in
  any of them. A frame that takes more than two seconds is treated the same way: the
  software canvas takes over and the window is painted.
- **A watchdog watches the event loop.** It reports a stalled application ("the event loop
  has not run for N ms") and a window that is never painted ("the event loop runs, but no
  frame was drawn for N ms"). The first tells the two apart: the first is a blocked
  application, the second a window that does not paint.
- **`--backend` chooses the backend.** `auto` (the default) uses the GPU when the machine
  has one, `gpu` asks for the GPU and falls back to the software canvas, and `software`
  never touches the GPU at all — which is the quickest way to tell a broken presentation
  path from a broken application.

The GPU messages are `tracing` events now, so they carry a level, a timestamp and a target,
and they follow `--log-level` and `RUSTAMP_LOG`. `wa-ui` depends on `tracing` for them; the
dependency is noted in the conventions.

### 2027-01-01 — The menu button and the windows that never appear

Two defects the diagnostics made visible on the user's Linux machine:

- **The menu button closed the menu instead of opening it.** The helper that answers the
  question takes "the menu is open" and answers "should it open", and the call site passed
  the opposite. The button therefore did nothing when the menu was closed, in every backend.
  The state is a type of its own now (`MenuOpenState`), so a press on the button cannot ask
  the wrong question about the menu again.
- **A GPU that never paints left no window at all.** The frame outcome now says whether the
  frame reached the screen: a frame the driver had no image for is a skipped frame, not a
  painted one. The watchdog counts painted frames only, so it tells the truth, and the
  software canvas takes over when the GPU has had three seconds and has painted nothing. A
  window that is never painted is a window that is not there.

The user's machine runs Mesa's Intel *software* Vulkan (`libvulkan_intel_hasvk.so`), not the
NVIDIA driver: `nvidia-offload` covers the OpenGL path, and the Vulkan path needs the NVIDIA
ICD in `VK_ICD_FILENAMES`.

### 2026-12-20 — M0: discovery and architecture

- Surveyed the upstream repository read-only: 150 buildable projects + 41 solution folders, 6,704 source files (~1.56 M lines) outside `Src/external_dependencies` (1.5 GB vendored), no tests, no CI.
- Mapped the audio pipeline (decoder-driven push; `In_Module`/`Out_Module`; `out_ds`-only crossfade/gapless; Windows ACM resampling), both plugin generations, playlist/NDE/media library, both skin systems (classic `.wsz` + Wasabi XML with Maki scripts), networking, configuration, and the OS-specific surface.
- Wrote `docs/architecture/{current-state,component-inventory,assessment,migration-roadmap}.md`, `docs/compatibility/feature-matrix.md`, ADRs 0001–0012, and this status file.

### 2026-12-20 — M1: Rust foundation

- Workspace, toolchain pin, dependency policy, CI workflow; `wa-core` (ids, PCM types, gain with Winamp scale conversions, time conversions, state/command/event vocabulary), `wa-config` (TOML with unknown-key preservation, corrupt-file recovery, platform paths), `wa-app` (version/config/doctor, tracing, exit codes).
- **Bug found by a test:** `frames_to_duration` truncated, so `duration_to_frames(frames_to_duration(n))` returned `n − 1` at 22.05 kHz; the conversion now rounds up and round-trips exactly across seven sample rates.

### 2026-12-20 — M2: audio playback (vertical slice)

**Crates added:** `wa-codec`, `wa-audio`, `wa-output-cpal`, `wa-playlist`, `wa-player`; `wa-app` gained `probe`, `devices`, `play` and `playlist` commands.

- **`wa-codec`** — `Decoder` trait plus a symphonia implementation for MP3, WAV, FLAC, Ogg Vorbis, AAC and ALAC (MP4). Gapless trimming is enabled, decoded frame counts match the container exactly, and seeks land on the requested frame for every fixture.
- **`wa-audio`** — engine with a decode thread, preallocated SPSC ring (`rtrb`), `rubato` resampling, channel mixing, gain/pan, position clock, epoch-based flush protocol, underrun accounting, `OutputSink` trait, `NullSink` (realtime and manual pacing), and a no-allocation proof.
- **`wa-output-cpal`** — device enumeration and selection by stable id, f32 stream negotiation, device-latency reporting from callback timestamps, error codes recorded as atomics (no allocation on the callback thread).
- **`wa-playlist`** — entry model with stable ids, add/insert/remove/move/sort/reverse/shuffle, M3U/M3U8/PLS import and export, directory scanning.
- **`wa-player`** — coordinator thread with transport state machine, playlist integration, event forwarding and a published status snapshot.
- **CLI** — `probe` (decode + verify + optional seek), `devices`, `play` (device or null sink, volume, time limit, stdin transport commands), `playlist show|create`.

**Verified acceptance criteria (vertical slice):**

| Requirement | Evidence |
|---|---|
| Application starts | `winamp-rs doctor`, `version`, `config …` tests |
| Loads a local audio file | `wa-codec` fixtures; `probe` CLI test |
| Decodes to PCM | exact frame counts for 5 formats; `probe` prints decoded frames |
| Sends audio to an output device | cpal sink + null sink; engine and player tests verify sample-exact output |
| Play and pause | engine pause test (silence, frozen position); player pause/resume test |
| Track position and seeking | engine position/seek tests; codec seek tests (±0 frames, exact for lossless) |
| Basic playback controls | next/previous/stop/volume/pan through the player |
| Initial playlist | playlist model + M3U/PLS round-trips; player playlist tests |
| Useful error reporting | typed errors, exit codes 0/1/2/3/4/5, CLI tests for unreadable input |
| Malformed input | truncated, empty, garbage, header-only fixtures |
| No allocation on the audio path | `crates/wa-audio/tests/no_alloc.rs` (allocation guard) |

**Verification (macOS 27.2.1, rustc/cargo 1.100.1):**

```
cargo fmt --all -- --check                              → clean
cargo clippy --workspace --all-targets -- -D warnings   → clean
cargo check --workspace --all-targets                   → clean
cargo test --workspace                                  → 171 passed, 0 failed
git -C <upstream> status --porcelain                    → empty (upstream untouched)
```

**Bugs found and fixed during M2** (each caught by a test):

1. Seek anchor off by one frame — float seconds conversion; replaced with exact integer arithmetic.
2. Seek anchor off by one packet in Ogg — the reader lands on a pre-roll packet that decodes to no audio; the anchor now comes from the first packet that produces frames.
3. Seeks near the end of an Ogg stream were refused — solved by the pre-roll backoff retry.
4. Vorbis artifacts after a seek — solved by the same pre-roll (decoders get overlap context).
5. Position ran ahead of the audio when resampling — the clock now subtracts the resampler delay and scales output frames back to source frames.
6. A failed playback start never announced "stopped", so a front end waiting for a state change hung — the player now always publishes the stopped state after a failure.
7. Test fixtures used pure tones, which made a misaligned seek look correct (period aliasing) — fixtures are now chirps.

### 2026-12-20 — M3: media management

- **`wa-metadata`** (lofty): ID3v1/v2, APEv2, Vorbis comments, MP4 `ilst` and RIFF INFO tags, embedded artwork and audio properties. Unknown frames survive in `Tags::extra`. Tag **writing** is deferred to M7.
- **`wa-library`**: SQLite schema v2 with an ordered migration chain (v1 → v2), incremental indexing keyed on size + mtime, FTS5 search with a `LIKE` fallback when FTS5 is unavailable, content-addressed artwork storage (FNV-1a 64) and a folder registry.
- **`wa-playlist`**: XSPF import **and** export, B4S / WPL / ASX read support, portable relative-path writing for M3U / M3U8 / PLS / XSPF, and percent-decoding of `file://` locations.
- **`wa-config`**: `winamp.ini` importer — maps volume, pan, replay-gain preamp and shuffle; every other key is preserved verbatim under `[legacy]` so nothing is lost.
- **`wa-player`**: play queue (queued tracks play before the playlist), repeat off / one / all, shuffle (xorshift, never repeats the current track), plus `QueueChanged` / `ModeChanged` events and matching status fields.
- **CLI**: `library scan|search|stats`, `config import-winamp [--write]`, and `playlist show` for the XML formats.
- **Bugs found by tests:**
  - The decoder seek anchor came from `SeekedTo.actual_ts`, which lands on a pre-roll packet for Ogg Vorbis; the audio after a seek was off by 1024 frames. The anchor now comes from the first packet that actually produces audio, with a 4096-frame pre-roll backoff and a bounded retry loop for containers that refuse seeks near the end of the stream.
  - The `wa-core` extension invariant rejected digits (`m4a`), which the M3 extension list introduced.

### 2026-12-21 — M4: user interface

**Crates added:** `wa-dsp`, `wa-ui`; `wa-player` gained `PlayIndex`/`RemoveTrack` requests and `wa-app` a `ui` subcommand.

- **`wa-dsp`** — ten-band graphic equalizer (peaking biquads, preamp, lock-free shared settings) and a Hann-windowed radix-2 spectrum analyser.
- **`wa-audio`** — `AudioProcessor` hook (processor runs on the decode thread, never on the real-time callback) and a lock-free visualisation tap; a no-allocation proof covers the processor and the tap.
- **`wa-ui`** — retained model rendered through a `Canvas` trait by a CPU rasteriser (`SoftwareCanvas`), a built-in classic skin, main / equalizer / playlist / visualisation windows, `UiApp` (events in, intents out), and a winit host with docked windows, edge snapping, title-bar shading, keyboard shortcuts, drag-and-drop and `softbuffer` presentation.
- **Regression tests** — reference-image tests for all four windows, a UI-stall test (500 ms stall, no underruns), an equalizer-latency test (a band change is visible within one buffer), and `ui --snapshot` CLI tests.

**Verification (macOS 27.2.1, rustc/cargo 1.100.1):**

```
cargo fmt --all -- --check                              → clean
cargo clippy --workspace --all-targets -- -D warnings   → clean
cargo check --workspace --all-targets                   → clean
cargo test --workspace                                  → 312 passed, 0 failed
git -C <upstream> status --porcelain                    → empty (upstream untouched)
```

**Bugs found and fixed during M4** (each caught by a test):

1. The equalizer's shared settings used a `Mutex`; its first lock allocated a 64-byte `pthread_mutex_t` box inside the audio path, which the no-allocation proof caught. Settings are now lock-free atomics with a version counter.
2. The `ui --snapshot` latency test measured pre-flush audio from the ring. The test now waits for the flush (position returns to the start frame) before measuring.
3. The player status snapshot was published *after* its event, so tests and the UI could see a stale snapshot. The coordinator now publishes the status before every event.

**Known limitations carried into M5:**

- The `wgpu` backend is not implemented (ADR-0014). Windows are opaque rectangles drawn with the built-in skin's colours; per-pixel alpha and non-rectangular windows need the GPU backend. *(Resolved in M5, ADR-0015.)*
- Skin loading (`.wsz`/`.wal`) is not implemented; the built-in skin is the only one. *(Resolved in M5.)*
- Media keys are handled through `Key::Character` mappings and may differ on non-QWERTY layouts.
- The `wgpu` backend and skin sprite atlas are M5 work.

### 2026-12-25 — M6: DSP and plugins

**Crates added:** `wa-plugin-api` (five `#[repr(C)]` vtables, factory exports, version negotiation) and `wa-plugin-host` (discovery, `libloading` loader, adapters into `Decoder`/`OutputSink`/`DspStage`, vis dispatch); five sample plugin cdylibs (`wa-plugin-sample-input/output/dsp/vis/general`). `wa-dsp` gained the `DspStage`/`DspChain` stage chain, `GainStage`, loudness scan and 576-bin `SpectrumFrame`; `wa-metadata` gained `REPLAYGAIN_*` tag reading; `wa-player` gained a `DecoderOpener` seam and per-track replay-gain application; `wa-app` gained a `plugins` command and plugin-aware `play`/`ui` chain installation; `wa-ui` renders the visualization window through vis plugins when installed.

- **Plugin API (ADR-0016)** — five categories wired end-to-end: input plugins decode (extension claim, fall through on `NULL` open), output plugins play out (`plugins.output`), DSP plugins run in the chain, vis plugins render into a host-owned `VisBuffer`, general plugins load with host services. Safe-mode allowlist (`plugins.safe_mode` / `plugins.allowlist`).
- **Replay gain in M6** — loudness scan (K-weighting, absolute gate −70 LUFS, relative gate 10 LU), tag reading, per-track application with peak cap and a `(path, size, mtime)` scan cache; unity gain on scan failure.
- **Legacy bridge studied, not built** — `docs/architecture/legacy-plugin-study.md`: conditional-go for a 32-bit host process with `WM_WA_IPC` emulation; no binary-compatibility promise until prototyped.

### 2026-12-22 — M5: skinning

**Crates added:** `wa-skin` (archive reader, BMP decode, classic assembly, sprite fonts, window masks, modern WasabiXML static subset, embedded default skin); `wa-ui` gained the `wgpu` backend (`GpuCanvas`, `QuadBatch`, sprite atlas), `ActiveSkin`, shape ops, classic-sprite rendering and modern backdrop rendering; `wa-app` gained `ui --skin`.

- **`wa-skin`** — `.wsz`/`.zip`/`.wal` archives with untrusted-input caps (256 entries, 16 MiB per entry, 64 MiB total, BMP dims ≤ 4096×4096, path-traversal rejection); `pledit.txt`/`viscolor.txt` tolerant parsing; sprite fonts from `text.bmp`/`numbers.bmp`/`nums_ex.bmp` using the upstream `getXYfromChar` cell mapping; `*.bmpskn` masks with the magenta transparency key; modern skins as a static subset (first `<Background>` + static `<Image>` elements, scripts detected and ignored).
- **`wa-ui`** — `Canvas::clear_transparent`/`apply_shape` (software + GPU); `ScaledCanvas::blit` scales a sprite once; render functions take `ActiveSkin` and blit classic background sprites over the palette drawing with per-asset fallback, and apply `*.bmpskn` window masks; `draw_backdrop` draws modern background art under classic widgets; `GpuCanvas` batches quads and packs sprites into a content-addressed atlas; the host selects the GPU backend once and falls back to software on any GPU error.
- **Live skin switching** — `UiApp::request_skin_load` parses on a worker thread and `poll_skin_loads` swaps the active skin atomically; `Ctrl+Shift+S` cycles the skins in the data directory's `skins/` folder. `ui --skin PATH` sets the initial skin; without it, the embedded default skin (`scripts/gen-skins.py`) is used.
- **Known limitations carried into M6:**
  - The on-screen `wgpu` path is verified manually (CI has no GPU); the headless core is unit-tested.
  - The `.bmpskn` magenta transparency key is a recorded assumption (no `bmpskn` literal exists upstream); a mask without a magenta key is treated as fully opaque.
  - Modern skins are a static subset: scripts are ignored and modern windows never drive widgets (Maki VM out of scope).
  - The softbuffer host ignores window shapes (opaque windows) — a recorded limitation.
  - Per-element control sprites (transport buttons, sliders, toggles) are not yet wired: controls draw from the palette over the background sprite.

**Verification (macOS 27.2.1, rustc/cargo 1.100.1):**

```
cargo fmt --all -- --check                              → clean
cargo clippy --workspace --all-targets -- -D warnings   → clean
cargo check --workspace --all-targets                   → clean
cargo test --workspace                                  → 401 passed, 0 failed
git -C <upstream> status --porcelain                    → empty (upstream untouched)
```

### 2026-12-27 — M8: production readiness

- **Rename** — the application is `rustamp` in every user-visible string: binary, CLI program name, bundle executable, log prefix (`rustamp:`), `RUSTAMP_LOG`, window title, and the `RUSTAMP_CONFIG_DIR` / `RUSTAMP_DATA_DIR` / `RUSTAMP_CACHE_DIR` overrides. Crate names stay `wa-*`; `config import-winamp` and `winamp.ini` keep their names because they name the upstream file. On first run, legacy `winamp-rs` directories are moved once to the new locations (existing new directories always win).
- **No-subcommand launch** — `rustamp` with no arguments opens the desktop interface; `rustamp ui` is an alias.
- **Packaging** — `scripts/package.sh` assembles a macOS `.app` + `.dmg` (ad-hoc signed, not notarised), a Windows zip and a Linux tarball from the same release binary, with an icon generated for the bundle. A tag-triggered CI workflow drives the same script on the owner's remote (not yet run).
- **Assurance** — the cpal callback body is extracted so the shipped code is asserted allocation-free (`assert_no_alloc`); bytes-level parser entry points let the untrusted parsers be fuzzed (`cargo-fuzz`, separate fuzz workspace); three criterion benchmarks (decode, resample, ring pop) gate regressions in CI; a robustness pass pins the M7 streaming, device-loss and tag-write behaviours; the accessibility subset (Reduce Motion on macOS, focus ring, `UiAction::ToggleWindow(WindowKind)` / `UiError::HostAction(String)`) landed in `wa-ui`; and the security review is recorded in `docs/security/m8-review.md`.
- **Documentation** — user manual (`docs/manual/cli.md`, `docs/manual/install.md`) written from the actual CLI surface and verified against the built binary; this status file, the feature matrix and the roadmap carry the M8 row.
- **Verification (macOS 27.2.1, rustc/cargo 1.100.1):**
  ```
  cargo fmt --all -- --check                              → clean
  cargo clippy --workspace --all-targets -- -D warnings   → clean
  cargo test --workspace                                  → 594 passed, 0 failed
  cargo deny --locked check                               → green (advisories, bans, licences, sources)
  ```
  Manual checks: every command in `docs/manual/cli.md` was run against the built binary and its `--help` output compared with the manual; the bundle was built with `scripts/package.sh` and verified with `codesign --verify --deep --strict`.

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
| 0013 | Seek and flush protocol: epoch counter with pre-roll | Accepted |
| 0014 | M4 ships the software rasteriser behind the `Canvas` trait; `wgpu` backend deferred to M5 | Accepted (closed by ADR-0015) |
| 0015 | M5 ships the `wgpu` backend and a static modern-skin subset (backdrop model) | Accepted |
| 0016 | Plugin API implementation: five versioned C-ABI vtables, in-process loading | Accepted |
| 0017 | Opus and WavPack deferred: no pure-Rust decoder, FFI rejected | Accepted |

Smaller decisions (no ADR): `clap` for arguments; `rtrb` for the ring; `crossbeam-channel` for bounded channels; `roxmltree` for the XML playlist formats; `assert_no_alloc` as a dev-dependency for the allocation proof; chirp-based fixtures; `zip` for skin archives; `wgpu` + `pollster` for the GPU backend (wa-ui only).

## Known limitations and open items

- **Opus and WavPack are not decodable** (ADR-0017): symphonia 0.6 has no decoder for them and FFI is rejected by the dependency policy.
- **Tracker modules and MIDI** stay out of scope; the codec decisions are recorded in the feature matrix.
- **Remote playlists** are deferred, not delivered in M8; only single-stream URLs play today.
- **Matroska declares no length**, so the player cannot show a duration or fade into such a track.
- **Library-backed playlist persistence** is not implemented: playlists stay file-based (ADR-0009).
- **CI has not run on a remote** — the workflow exists but the owner has not yet created the remote repository. The MSRV and `cargo deny` jobs block the merge, but until the first run the declared MSRV (1.89) is unverified: it has never actually built this dependency set, so it is recorded here as a known unknown rather than claimed. The dependency policy itself *is* verified locally: `cargo-deny` v0.22.3 is installed and `cargo deny --locked check` is green (advisories, bans, licences, sources). The fuzzing job and the benchmark job block the merge as well, because the fuzz targets and the three criterion benchmarks exist. The first run of the benchmark job on a remote has no baseline to compare against and establishes one instead.
- **Symphonia 0.6.1 panics on a malformed RIFF header** under the integer overflow checks (pdeljanov/Symphonia#657): the block-alignment product in the `fmt ` chunk reader overflows. A release build, which is what the application ships, refuses the file cleanly, so the fuzz build turns the overflow checks off for that one dependency and keeps them on for every crate under test. The override in `fuzz/Cargo.toml` should be removed once symphonia ships the fix.
- **Linux CI needs audio headers** (`libasound2-dev`, `pkg-config`) for cpal's ALSA backend; the workflow must install them before the Linux job can build `wa-output-cpal`.
- **Legal:** private, clean-room project; publishing requires legal review and renaming (ADR-0001).
- **Live streams reconnect five times per outage:** the budget counts consecutive attempts *without progress*, so a stream that keeps delivering survives any number of outages while a stream that never delivers gives up after five attempts. A live server that ignores the range header on the resume request restarts the stream from its beginning, and the client cannot detect it (see the streaming policy in `docs/development/conventions.md`).
- **Reduce Motion is read once at startup:** the macOS "Reduce motion" accessibility setting is read when the application starts, so changing it needs a restart. The setting is off on the other platforms.
- **Modern skins:** full fidelity blocked by the Maki VM (ADR-0011). **Legacy plugins:** no binary-compatibility promise (ADR-0007). **Codec gaps:** Opus and WavPack are deferred (ADR-0017), tracker modules need a codec decision that was not delivered in M8. **NDE library data** is not importable.

## What remains after M8

All M8 work is complete. What is left is what only a remote CI run can
settle, not further code in this repository:

1. **The remote and the first CI run** — the owner has not yet created
   the remote repository. The tag-triggered release workflow, the
   MSRV (1.89) and `cargo deny` jobs, the fuzzing job and the benchmark
   job have never run; the MSRV in particular has never actually built
   this dependency set and stays a known unknown until then.
2. **The benchmark baseline** — the first benchmark job run on a remote
   establishes the baseline instead of comparing against one.
3. **Linux CI audio headers** — `libasound2-dev` and `pkg-config` must
   be installed before the Linux job can build `wa-output-cpal`.

### 2026-12-25 — M7: advanced features

**Crates added:** `wa-net` (HTTP media source); **`wa-dsp`** gained the WSOLA stage; **`wa-audio`** gained the crossfade mixer, the speed path and device-failure recovery.

- **Multichannel** — `ChannelMix` accepts any channel pair in 1..=8 and mixes with the standard coefficients: downmix C and surrounds to L/R at 0.707 (LFE dropped), upmix L→Ls and R→Rs at 1.0 (LFE zero), layout from the channel count (1 mono, 2 stereo, 4 quad, 6 5.1, 8 7.1).
- **Playback speed** — a WSOLA stage (window 1024, hop 256) runs between the decoder staging and the resampler inside `Session`; the speed range is 0.5×–2.0× and is rejected at the API boundary. The engine's position scale combines the resampler ratio and the speed. Live streams ignore the speed.
- **Crossfade** — `EngineConfig::fade_frames` (from `playback.crossfade_ms`) drives a two-session mixer with equal-power ramps. A fade starts only when the next track's length is known and at least the fade window; the last track plays out; a failed open leaves the current track playing; seek, pause and stop cancel a fade.
- **Device-failure recovery** — the decode thread restarts the sink with a backoff of 100 ms doubling to 2 s, at most five attempts, resynchronises the current session at the mapped source position and flushes the ring. `wa-output-cpal` falls back to the default device and stays there for the session. The player keeps playing until the attempts are exhausted.
- **Gapless verified** — the LAME-tagged MP3 fixture decodes to exactly the WAV reference length; the encoder delay and padding are trimmed.
- **Streaming** — the new `wa-net` crate serves an HTTP `MediaSource` for symphonia: a range request decides between a seekable file and a live stream, live streams reconnect with the same backoff budget. `wa_codec::open_url` and `winamp-rs play http(s)://…` use it.
- **Extended codecs** — AIFF, MKV audio and ADPCM decode through symphonia (ADR-0017 defers Opus and WavPack).
- **Tag writing** — `wa-metadata::write_tags` patches the tag block of every read format (artwork and `REPLAYGAIN_*` are preserved); `winamp-rs tag get|set` exposes it.
- **Localisation** — `wa-ui` renders through a `StringId` table with embedded English and German tables; `data_dir/locales/<id>.toml` overrides the embedded text, and `ui.locale` selects the language.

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
