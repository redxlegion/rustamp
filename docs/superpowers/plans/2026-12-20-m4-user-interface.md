# Milestone 4 — User Interface Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship the classic Winamp desktop experience — main window, equalizer, playlist editor and visualisation — rendered by our own engine, driven by `wa-player`, with a real (not mocked) equalizer and spectrum analyser in the audio path.

**Architecture:** `wa-ui` owns a retained model fed by `wa-player` events and renders it through a `Canvas` trait. The M4 backend is the CPU rasteriser that ADR-0008 already specifies as the software fallback; the `wgpu` backend is a later task behind the same trait. Audio processing additions (`wa-dsp`) enter the engine on the decode thread: an `AudioProcessor` hook and a lock-free visualisation tap, never on the real-time callback.

**Tech Stack:** Rust 2024 (MSRV 1.89), `winit` 0.30 (windowing), `softbuffer` 0.4 (CPU framebuffer presentation), `font8x8` 0.3 (bitmap glyphs until skins arrive in M5), `png` 0.18 (snapshot output), `rtrb` (already used) for the visualisation tap.

**Spec:** `docs/architecture/migration-roadmap.md` §M4 (goal, scope, acceptance criteria) and `docs/architecture/adr/0008-ui-rendering-winit-wgpu.md`.

## Global Constraints

- Workspace conventions in `docs/development/conventions.md` apply: `thiserror` in libraries, `anyhow` only in `wa-app`, `tracing` for diagnostics, no logging from the real-time audio callback, no allocation in steady-state audio paths.
- Real-time rule: the cpal callback only pulls from the ring. Anything new (EQ, visualisation tap) runs on the decode thread or the UI thread.
- Dependency rules (ADR-0002 + conventions): only `wa-output-cpal` may depend on `cpal`; only `wa-ui` may depend on `winit`, `softbuffer`, `font8x8`, `png`; `wa-dsp` depends on `wa-core` only.
- Every new public item is documented; `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all -- --check` must stay clean.
- Fixed test commands: `cargo test -p <crate>` while iterating, `cargo test --workspace` before each commit.
- UI thread must never block audio: no locks shared with the audio path, no synchronous library or filesystem work on the UI thread.
- Windows are fixed-size classic geometry scaled by an integer factor; no fractional scaling.

## Review Focus

Inputs and conditions the roadmap implies but no single task's tests naturally cover. Each line gets a test in the owning task.

1. **A window is smaller than its layout** (user resizes, or a platform reports a tiny surface): rendering must clip, never panic or write out of bounds — Task 4 owns the clip test.
2. **DPI/scale changes at runtime** (`--scale`, or a scale-factor change event): the layout must re-render at the new integer scale with identical relative geometry — Task 8.
3. **EQ settings change while audio is playing**: the change must reach the audio path within one buffer and must not restart playback or drop samples — Task 3.
4. **The UI thread stalls** (slow redraw, blocked on a channel): playback must continue without underruns — Task 9.
5. **Playlist grows past the visible window**: scrolling, selection and the "current track" highlight must stay consistent — Task 6.
6. **Malformed or hostile skin definition values** (out-of-range rects, empty sprite sets) in the built-in skin data must not panic — Task 5 (they are compile-time constants today, but the loader validates them).

---

### Task 1: `wa-dsp` — graphic equalizer

**Files:**
- Create: `crates/wa-dsp/Cargo.toml`, `crates/wa-dsp/src/lib.rs`, `crates/wa-dsp/src/equalizer.rs`, `crates/wa-dsp/src/error.rs`
- Test: `crates/wa-dsp/tests/equalizer.rs`

**Interfaces:**
- Consumes: `wa_core::StreamFormat` (sample rate, channels).
- Produces:
  - `pub struct EqualizerSettings { pub enabled: bool, pub preamp_db: f32, pub bands_db: [f32; 10] }` — `Copy`, `Default` (disabled, 0 dB everywhere), `PartialEq`.
  - `pub const EQ_BAND_HZ: [f32; 10]` — classic centres `60, 170, 310, 600, 1000, 3000, 6000, 12000, 14000, 16000`.
  - `pub const EQ_MAX_DB: f32 = 12.0`.
  - `pub struct EqualizerHandle` — cloneable handle to the live settings; `pub fn new(settings: EqualizerSettings) -> Self`, `pub fn settings(&self) -> EqualizerSettings`, `pub fn set(&self, settings: EqualizerSettings)`.
  - `pub struct Equalizer` — implements `wa_audio::AudioProcessor` (Task 3); `pub fn new(handle: &EqualizerHandle) -> Self`, `pub fn set_sample_rate(&mut self, sample_rate: u32)`, `pub fn reset(&mut self)`.
  - `pub fn db_to_gain(db: f32) -> f32`.

- [ ] **Step 1: Write the failing tests** in `crates/wa-dsp/tests/equalizer.rs`
  - `flat_settings_reproduce_the_input`: `EqualizerSettings::default()` with `enabled = true` and all bands 0 dB, feed a 1 kHz sine, assert output samples equal input within `1e-4`.
  - `a_boosted_band_increases_energy_at_its_centre`: +12 dB at band index 4 (1 kHz), 1 kHz sine in → output RMS / input RMS within 3.5–4.5 (≈ +12 dB, i.e. 3.98×).
  - `a_cut_band_attenuates_its_centre`: −12 dB at band 4 → RMS ratio between 0.2 and 0.3.
  - `preamp_scales_the_whole_signal`: preamp +6 dB with flat bands → RMS ratio within 1.9–2.1.
  - `out_of_range_settings_are_clamped`: `bands_db[0] = 40.0` behaves like +12 dB (RMS ratio below 4.6) and never produces `NaN`.
  - `disabled_equalizer_is_transparent`: `enabled = false` with +12 dB on every band → output equals input exactly.
  - `settings_changes_apply_without_recreating_the_processor`: boost band 4, process a block, `handle.set(...)` to flat, process the next block; assert the second block's energy matches flat behaviour.
  - `stereo_channels_are_processed_independently`: interleaved L/R with different content keeps channel separation (L output matches L-only processing).
  - `reset_clears_filter_state`: process, `reset()`, process again → identical output to a fresh equalizer.
- [ ] **Step 2: Run the tests and verify they fail** (`cargo test -p wa-dsp` → no such crate).
- [ ] **Step 3: Implement** `Equalizer` as a cascade of RBJ peaking biquads per channel (coefficients recomputed when the settings version or sample rate changes; state per channel; in-place processing; no allocation after construction).
- [ ] **Step 4: Run the tests and verify they pass.**
- [ ] **Step 5: Commit** — `M4: wa-dsp graphic equalizer`.

---

### Task 2: `wa-dsp` — spectrum analyser

**Files:**
- Create: `crates/wa-dsp/src/analyser.rs`
- Test: `crates/wa-dsp/tests/analyser.rs`

**Interfaces:**
- Consumes: nothing (pure DSP).
- Produces:
  - `pub struct SpectrumAnalyser` — `pub fn new(fft_size: usize, bands: usize) -> Self` (fft_size must be a power of two; constructor clamps to 256..=4096), `pub fn push(&mut self, sample: f32)`, `pub fn push_interleaved(&mut self, samples: &[f32], channels: u16)`, `pub fn bands(&mut self, out: &mut [f32])` (fills up to `bands` values in 0.0..=1.0, log-spaced), `pub fn reset(&mut self)`.
  - `pub fn magnitude_spectrum(input: &[f32], out: &mut [f32])` — Hann-windowed radix-2 FFT magnitudes, for tests and reuse.

- [ ] **Step 1: Write the failing tests**
  - `a_sine_lands_in_its_own_bin`: 4096-sample FFT of a 1 kHz sine at 44.1 kHz → the maximum magnitude bin is within ±1 of `round(1000 * 4096 / 44100)`.
  - `parseval_holds_for_a_full_scale_sine`: sum of squared magnitudes equals `N * A²/2` within 1 %.
  - `silence_produces_zero_bands`.
  - `bands_are_monotonic_in_frequency_for_a_chirp` — optional smoke test: energy moves upward as the input frequency rises.
  - `push_interleaved_downmixes_to_mono`: identical L and R produce the same spectrum as mono input.
  - `out_of_range_fft_sizes_are_clamped`: `SpectrumAnalyser::new(1000, 16)` and `new(1 << 20, 16)` both construct and produce bands without panicking.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** the FFT in place with preallocated scratch buffers; band edges log-spaced from 40 Hz to 16 kHz; band values normalised and clamped to 0..=1.
- [ ] **Step 4: Run the tests and verify they pass.**
- [ ] **Step 5: Commit** — `M4: wa-dsp spectrum analyser`.

---

### Task 3: engine integration — processor hook and visualisation tap

**Files:**
- Modify: `crates/wa-audio/src/lib.rs`, `src/session.rs`, `src/engine.rs`, `src/error.rs`
- Create: `crates/wa-audio/src/processor.rs`
- Test: `crates/wa-audio/tests/dsp.rs`, extend `crates/wa-audio/tests/no_alloc.rs`

**Interfaces:**
- Produces:
  - `pub trait AudioProcessor: Send { fn process(&mut self, samples: &mut [f32], format: StreamFormat); fn reset(&mut self); }` in `wa-audio::processor`.
  - `Engine::set_processor(&self, processor: Option<Box<dyn AudioProcessor>>) -> Result<(), AudioError>` — sends the processor to the decode thread; applied after resampling and channel mixing, before gain.
  - `Engine::visualization_consumer(&self) -> rtrb::Consumer<f32>` — mono samples after processing (post-gain), one value per frame; the UI drains it.
  - `Engine::reset_processor(&self)` is implied by `AudioProcessor::reset`; no extra API.
- Consumes: `wa_dsp::Equalizer` (Task 1) must implement `AudioProcessor` — add the `impl` in `wa-dsp` guarded by its `wa-audio` dependency (Task 1 may leave a `todo` marker; this task completes it).

- [ ] **Step 1: Write the failing tests** in `crates/wa-audio/tests/dsp.rs`
  - `a_processor_sees_every_frame`: counting processor; play a fixture through a manual `NullSink`; assert the counted frames equal the decoded frames and the counter never exceeds the decoded total.
  - `processor_output_reaches_the_sink`: processor that adds a constant `0.25`; assert pumped sink samples are shifted by `0.25` (within `1e-5`) relative to a run without the processor.
  - `changing_the_processor_does_not_interrupt_playback`: swap processors mid-stream; assert no `SourceEnded`/`Underrun` events and the frame count continues.
  - `visualization_consumer_receives_mono_samples`: after playing one second, drain the consumer and assert a non-empty, finite sample stream whose count is ≤ decoded frames.
  - `the_audio_path_stays_allocation_free_with_a_processor`: extend `tests/no_alloc.rs` with a session that installs a biquad-style processor and asserts `assert_no_alloc` over decode → process → ring push.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** `EngineCommand::SetProcessor`, thread ownership in `DecodeThread`, in-place processing in `Session::produce`, and the rtrb producer/consumer pair (capacity = 4 seconds at the output rate, preallocated).
- [ ] **Step 4: Run `cargo test -p wa-audio` and verify all tests pass** (existing engine/no-alloc tests must stay green).
- [ ] **Step 5: Commit** — `M4: engine processor hook and visualisation tap`.

---

### Task 4: `wa-ui` — canvas, software rasteriser and snapshots

**Files:**
- Create: `crates/wa-ui/Cargo.toml`, `src/lib.rs`, `src/canvas.rs`, `src/software.rs`, `src/font.rs`, `src/snapshot.rs`, `src/error.rs`
- Test: `crates/wa-ui/tests/canvas.rs`

**Interfaces:**
- Produces:
  - `pub struct Rect { pub x: i32, pub y: i32, pub width: i32, pub height: i32 }` with `contains(x, y)`, `intersect`, `is_empty`.
  - `pub trait Canvas { fn size(&self) -> (u32, u32); fn clear(&mut self, color: Color); fn fill_rect(&mut self, rect: Rect, color: Color); fn blend_rect(&mut self, rect: Rect, color: Color); fn blit(&mut self, source: &Sprite, dest: Rect); fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32); }`
  - `pub struct Color { pub r: u8, pub g: u8, pub b: u8, pub a: u8 }` (`Copy`, `const fn rgb`).
  - `pub struct Sprite { pub width: u32, pub height: u32, pub pixels: Vec<Color> }` with `Sprite::solid(width, height, color)` and `Sprite::from_fn`.
  - `pub struct SoftwareCanvas` — `pub fn new(width: u32, height: u32) -> Self`, `pub fn pixels(&self) -> &[u8]` (RGBA8), `pub fn scale(&self, factor: u32) -> SoftwareCanvas`.
  - `pub fn encode_png(canvas: &SoftwareCanvas) -> Result<Vec<u8>, UiError>`.
- Consumes: `font8x8::legacy::BASIC_LEGACY` for glyph bitmaps.

- [ ] **Step 1: Write the failing tests** in `crates/wa-ui/tests/canvas.rs`
  - `filling_a_rect_only_touches_its_pixels`: fill a 4×4 rect inside a 16×16 canvas; assert exactly 16 pixels changed and they are the fill colour.
  - `drawing_outside_the_canvas_is_clipped`: rect at `(-8, -8, 16, 16)` and rect fully outside → no panic, in-bounds pixels unchanged, in-bounds part filled.
  - `blending_uses_source_alpha`: 50 % alpha red over blue → channels match the documented formula.
  - `text_renders_the_expected_glyph_shape`: draw `"A"` at scale 1 and assert at least one lit pixel and at least one unlit pixel inside the glyph box.
  - `scaling_duplicates_pixels_exactly`: `scale(2)` produces a 2× canvas whose pixels are 2×2 blocks of the source.
  - `png_encoding_round_trips`: encode, decode with `png`, assert dimensions and a sampled pixel.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** the canvas trait, software rasteriser (bounds-checked writes only), 8×8 font rendering with integer scale, and the PNG encoder wrapper.
- [ ] **Step 4: Run the tests and verify they pass.**
- [ ] **Step 5: Commit** — `M4: wa-ui canvas and software rasteriser`.

---

### Task 5: default skin definition and the main window

**Files:**
- Create: `crates/wa-ui/src/skin.rs`, `crates/wa-ui/src/widgets.rs`, `crates/wa-ui/src/windows/mod.rs`, `crates/wa-ui/src/windows/main.rs`
- Test: `crates/wa-ui/tests/main_window.rs`

**Interfaces:**
- Produces:
  - `pub struct Skin` — colours, fonts and sprite rects for the built-in classic-style skin; `pub fn builtin() -> &'static Skin`, `pub fn validate(&self) -> Result<(), UiError>`.
  - `pub const MAIN_WINDOW_SIZE: (u32, u32) = (275, 116)`; `pub const EQ_WINDOW_SIZE: (u32, u32) = (275, 116)`; `pub const PLAYLIST_WINDOW_SIZE: (u32, u32) = (275, 232)`; `pub const VIS_WINDOW_SIZE: (u32, u32) = (275, 116)`.
  - `pub struct UiModel` — the retained model the windows render: `status: PlayerStatus`, `playlist: Vec<PlaylistRow>`, `selected: Option<usize>`, `scroll: usize`, `eq: EqualizerSettings`, `time_mode: TimeMode`, `title_scroll: f32`, `bands: Vec<f32>`.
  - `pub enum UiAction` — every user intent: `Play`, `Pause`, `Stop`, `Next`, `Previous`, `Seek(f32)`, `SetVolume(f32)`, `SetPan(f32)`, `ToggleShuffle`, `CycleRepeat`, `PlayIndex(usize)`, `RemoveIndex(usize)`, `SetEqBand(usize, f32)`, `SetEqPreamp(f32)`, `ToggleEq`, `ToggleTimeMode`, `AddPaths(Vec<PathBuf>)`, `Scroll(i32)`.
  - `pub fn render_main(canvas: &mut impl Canvas, model: &UiModel, skin: &Skin, scale: u32)` and `pub fn main_hit_test(x: i32, y: i32, skin: &Skin) -> Option<HitTarget>` where `HitTarget` enumerates buttons and sliders.
- Consumes: Task 4 canvas; `wa_player::{PlayerStatus, PlaybackState}`, `wa_core::{Volume, Pan}`, `wa_dsp::EqualizerSettings`.

- [ ] **Step 1: Write the failing tests** in `crates/wa-ui/tests/main_window.rs`
  - `the_main_window_renders_at_classic_size`: canvas 275×116 at scale 1 has no fully transparent region in the title bar and the transport area.
  - `the_time_display_shows_the_position`: model position 65 s → rendered canvas differs from the 0 s render and `main_hit_test` on the time area returns `HitTarget::TimeDisplay`.
  - `the_transport_buttons_are_hit_testable`: each documented button centre maps to its own `HitTarget` variant; a click 2 px outside every widget returns `None`.
  - `the_position_bar_maps_clicks_to_fractions`: clicking at 0 %, 50 % and 100 % of the bar width yields `UiAction::Seek` fractions within 0.02 of the expected value (after hit-testing and conversion).
  - `sliders_clamp_to_their_range`: dragging the volume slider beyond both ends yields 0.0 and 1.0, never out of range.
  - `the_builtin_skin_validates`: `Skin::builtin().validate()` is `Ok`.
  - `rendering_is_deterministic`: two renders of the same model produce byte-identical canvases.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** the skin data, widget helpers (button, slider, toggle, marquee) and the main-window renderer plus hit-testing.
- [ ] **Step 4: Run the tests and verify they pass.**
- [ ] **Step 5: Commit** — `M4: classic main window rendering`.

---

### Task 6: playlist, equalizer and visualisation windows

**Files:**
- Create: `crates/wa-ui/src/windows/playlist.rs`, `src/windows/equalizer.rs`, `src/windows/visualization.rs`
- Test: `crates/wa-ui/tests/windows.rs`

**Interfaces:**
- Produces: `render_playlist`, `playlist_hit_test`, `render_equalizer`, `equalizer_hit_test`, `render_visualization`, all with the same shape as the main window (canvas, model, skin, scale) and `Option<HitTarget>` hit-testing.
- Consumes: Task 5 `UiModel`, `Skin`, `HitTarget`, `UiAction`.

- [ ] **Step 1: Write the failing tests** in `crates/wa-ui/tests/windows.rs`
  - `the_playlist_lists_the_tracks_it_is_given`: three rows render three title lines; the selected row and the playing row differ from an unselected row.
  - `playlist_scrolling_stays_in_range`: `scroll` beyond the end clamps to the last page and never renders outside the window.
  - `double_clicking_a_row_plays_it`: `playlist_hit_test` on row 2 → `UiAction::PlayIndex(2)`.
  - `the_equalizer_exposes_eleven_sliders`: preamp plus ten bands are hit-testable and map to their own `UiAction` variants; a click outside returns `None`.
  - `equalizer_sliders_clamp_to_plus_minus_twelve_db`.
  - `the_visualisation_draws_bands_within_its_area`: bands `[0.0, 0.5, 1.0]` render three distinguishable columns and nothing outside the visualisation rect.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** the three windows.
- [ ] **Step 4: Run the tests and verify they pass.**
- [ ] **Step 5: Commit** — `M4: playlist, equalizer and visualisation windows`.

---

### Task 7: UI application state — events in, commands out

**Files:**
- Create: `crates/wa-ui/src/app.rs`
- Test: `crates/wa-ui/tests/app.rs`

**Interfaces:**
- Consumes: `wa_player::{Player, PlayerEvent, PlayerEventKind, PlayerRequest, PlayerCommand, RepeatMode}`, `wa_playlist::Playlist`, `wa_config` (EQ + UI settings), `wa_dsp::{EqualizerHandle, SpectrumAnalyser}`.
- Produces:
  - `pub struct UiApp` — `pub fn new(player: Player, settings: UiSettings) -> Self`, `pub fn model(&self) -> &UiModel`, `pub fn drain_events(&mut self)` (applies player events to the model), `pub fn poll_visualization(&mut self)` (drains the engine tap into the analyser), `pub fn handle_action(&mut self, action: UiAction) -> Result<(), UiError>` (translates to player requests/commands and updates local state), `pub fn tick(&mut self, dt: Duration)` (marquee and status refresh).

- [ ] **Step 1: Write the failing tests** in `crates/wa-ui/tests/app.rs`
  - `transport_actions_reach_the_player`: with a player on a null sink, `handle_action(UiAction::Play)` starts playback (status becomes `Playing` within the timeout) and `Stop` returns it to `Stopped`.
  - `seek_actions_move_the_position`: `Seek(0.5)` on a one-second fixture moves the reported position to ≈ 0.5 s.
  - `playlist_actions_update_the_model`: `AddPaths` grows the model rows and the player playlist; `RemoveIndex` shrinks both.
  - `player_events_update_the_model`: after a track ends, the model reports `Stopped` and no current track.
  - `equalizer_actions_update_the_shared_handle`: `SetEqBand(4, 6.0)` changes `handle.settings().bands_db[4]` and enables the EQ; `ToggleEq` flips `enabled`.
  - `volume_and_pan_actions_clamp_and_reach_the_player`.
  - `shuffle_and_repeat_actions_cycle_the_player_modes`.
  - `visualization_polling_fills_the_bands`: after playing a fixture, `poll_visualization` produces non-empty band data.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** the app state machine; no blocking calls, no locks shared with the audio thread.
- [ ] **Step 4: Run the tests and verify they pass.**
- [ ] **Step 5: Commit** — `M4: UI application state`.

---

### Task 8: winit hosting — windows, snapping, shading, input

**Files:**
- Create: `crates/wa-ui/src/host.rs`
- Test: `crates/wa-ui/tests/host_logic.rs` (pure logic, no window creation)

**Interfaces:**
- Produces:
  - `pub struct WindowLayout { pub main: Rect, pub eq: Rect, pub playlist: Rect, pub vis: Rect }` and pure functions `pub fn docked_layout(origin: (i32, i32), scale: u32) -> WindowLayout`, `pub fn snap_position(moving: Rect, others: &[Rect], threshold: i32) -> (i32, i32)` (magnetic edges), `pub fn shade_height(window: WindowKind) -> u32`.
  - `pub fn run(app: UiApp, options: HostOptions) -> Result<(), UiError>` — creates the winit windows and softbuffer surfaces, pumps events, redraws at ≤ 60 Hz, forwards input to `UiApp::handle_action`, and shuts the player down on exit.

- [ ] **Step 1: Write the failing tests** in `crates/wa-ui/tests/host_logic.rs`
  - `docked_windows_stack_vertically_without_gaps`: main, EQ and playlist share an x origin and their y ranges are contiguous.
  - `snapping_pulls_windows_within_the_threshold`: a window 6 px from another window's right edge snaps flush; a window 20 px away does not move.
  - `snapping_prefers_the_closest_edge`: two candidate edges within the threshold → the nearer one wins.
  - `shading_reduces_a_window_to_its_title_bar`: shaded height equals the documented title-bar height for each window kind.
  - `scaling_keeps_the_layout_proportional`: `docked_layout(origin, 2)` doubles every offset and size.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** the layout/snap/shade logic as pure functions, then the winit/softbuffer host on top of them (keyboard: space = play/pause, arrows = seek/volume, `z/x/c/v/b` = previous/play/pause/stop/next, `s` = shuffle, `r` = repeat; mouse: click, drag on sliders, wheel on the playlist, double-click title = shade).
- [ ] **Step 4: Run the tests and verify they pass** (`cargo test -p wa-ui`), and confirm the host compiles for the host platform with `cargo check -p wa-ui --all-targets`.
- [ ] **Step 5: Commit** — `M4: winit hosting, snapping and shading`.

---

### Task 9: `wa-app` integration, snapshots and regression tests

**Files:**
- Modify: `crates/wa-app/src/cli.rs`, `src/commands.rs`, `src/main.rs`, `crates/wa-app/Cargo.toml`
- Create: `crates/wa-ui/tests/snapshots.rs`, `crates/wa-ui/tests/stall.rs`, `crates/wa-ui/tests/eq_latency.rs`
- Create: `crates/wa-ui/tests/reference/*.png` (generated by the snapshot test on first run and committed)

**Interfaces:**
- Produces: `winamp-rs ui [--null] [--scale N] [--snapshot PATH] [--db PATH] [FILES...]` — `--snapshot` renders the four windows headlessly into one PNG and exits 0; without it the winit host runs.

- [ ] **Step 1: Write the failing tests**
  - `snapshots.rs::windows_match_their_reference_images`: render all four windows from a fixed model, compare with the committed references (max per-channel difference ≤ 2, differing pixels ≤ 0.1 %).
  - `stall.rs::a_stalled_ui_thread_does_not_starve_playback`: start a player with a real-time null sink on a long fixture, stall the test thread 500 ms while draining nothing, then assert no `Underrun` event was emitted and playback advanced.
  - `eq_latency.rs::equalizer_changes_apply_within_one_buffer`: play a tone, record output RMS, change a band by +12 dB, pump one buffer, assert the RMS changed and no underrun occurred.
  - `wa-app`: `ui --snapshot <path>` exits 0 and writes a PNG whose header and dimensions match; `ui --snapshot` with a missing fixture exits 5.
- [ ] **Step 2: Run the tests and verify they fail.**
- [ ] **Step 3: Implement** the `ui` subcommand, snapshot rendering, and the three regression tests; generate and commit the reference PNGs.
- [ ] **Step 4: Run `cargo test --workspace` and verify everything passes** (M1–M3 suites must stay green).
- [ ] **Step 5: Commit** — `M4: ui subcommand, snapshots and regression tests`.

---

### Task 10: documentation and milestone close-out

**Files:**
- Create: `docs/architecture/adr/0014-software-first-canvas.md`
- Modify: `docs/architecture/adr/0008-ui-rendering-winit-wgpu.md` (status note), `docs/project-status.md`, `docs/compatibility/feature-matrix.md`, `docs/development/conventions.md`, `README.md`

**Interfaces:** none (documentation only).

- [ ] **Step 1: Write ADR-0014** — M4 ships the software rasteriser behind the `Canvas` trait; the `wgpu` backend remains the target for M5 and is not implemented yet; record the trade-off (headless testability and deterministic screenshots now, GPU scaling later).
- [ ] **Step 2: Update ADR-0008** with a note that the software backend landed first and the wgpu backend is still pending.
- [ ] **Step 3: Update `docs/project-status.md`** — M4 milestone entry, what was verified (commands + test counts), known limitations (wgpu backend, skin loading, media keys on some platforms), and next tasks (M5 skinning).
- [ ] **Step 4: Update the feature matrix, conventions (dependency table + crate rules) and README (new `ui` command).**
- [ ] **Step 5: Run the full verification block** — `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --workspace --all-targets`, `cargo test --workspace` — and record the results in the status file.
- [ ] **Step 6: Commit** — `M4: documentation and milestone close-out`.

---

## Self-review notes

- **Spec coverage:** roadmap M4 scope maps to tasks — main window (5), EQ window + `wa-dsp` (1, 3, 6), playlist editor (6, 7), visualisation (2, 3, 6), snapping/docking/shading (8), always-on-top (8, host option), keyboard/media keys (8), EQ wired to `wa-dsp` (1, 3, 7). Acceptance criteria: pixel stability (5, 8), UI-thread stall (9), shared command channel (7), EQ latency (9), snapping (8), screenshot tolerance (9).
- **Not in this plan:** the `wgpu` backend (ADR-0008's primary renderer), skin loading (M5), media-key registration through platform APIs beyond keyboard events, drag-and-drop file loading (winit `DroppedFile` is wired in Task 8 only if it costs nothing; otherwise M5).
- **Type consistency:** `EqualizerSettings` (Task 1) is consumed by Tasks 5, 6, 7; `UiAction`/`HitTarget` (Task 5) are consumed by Tasks 6, 7, 8; `AudioProcessor` (Task 3) is implemented by Task 1's `Equalizer` — Task 3 owns the `wa-dsp` → `wa-audio` dependency edge and must add it to `wa-dsp/Cargo.toml` if Task 1 left it out.
