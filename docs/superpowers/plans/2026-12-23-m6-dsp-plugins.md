# M6 — DSP and plugins Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A versioned, native plugin API wired end-to-end — DSP stage chains with replay-gain scanning, five plugin categories (input, output, DSP, vis, general) loaded by a `wa-plugin-host`, five sample plugins, and host integration for every category.

**Architecture:** `wa-plugin-api` defines five `#[repr(C)]` vtables plus a host-services table; `wa-plugin-host` discovers, loads (libloading), version-negotiates and adapts plugins into existing traits (`Decoder`, `OutputSink`, `DspStage`). `wa-dsp` gains a `DspStage`/`DspChain` (an `AudioProcessor`), a `GainStage` for per-track replay gain, a loudness scan, and a 576-bin `SpectrumFrame`. The engine's single `AudioProcessor` slot and decode-thread DSP placement are unchanged.

**Tech Stack:** Rust 2024 edition, MSRV 1.89, `libloading` for plugin loading, `symphonia`/`cpal` as built-in fallbacks, `lofty` for `REPLAYGAIN_*` tags.

**Spec:** `docs/superpowers/specs/2026-12-23-m6-dsp-plugins-design.md` (read it alongside this plan; the builder-check rulings in it are binding).

## Global Constraints

- All work happens in `../winamp-rs` (the `winamp-rs` repository). Never modify the upstream `../winamp` tree.
- `#![forbid(unsafe_code)]` everywhere except the `wa-ui` host module (existing exception) and `wa-plugin-host` (new, documented exception — it is the sole plugin-loading crate and calls foreign function pointers).
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` must be green after every task.
- Commits use the eval `commit` namespace only: `const d = await commit.draft({ repo: "../winamp-rs" }); await d.take("**"); await d.commit(subject, { body: [...] })`. Never `git add` / `git commit -a`.
- DSP runs on the decode thread; the RT callback only pulls from the ring (no alloc, lock, log, or block there).
- Plugin strings are UTF-8 `(ptr, len)` pairs; host-owned buffers everywhere; a DSP stage may write between ½× and 2× its input frames.
- Plugin ABI 1.0 (`0x0100`) only: accept exactly `abi_version == 0x0100` with `struct_size >= size_of::<Table>()`; reject future minors, other majors, and malformed tables with typed errors.

## Review Focus

These inputs are implied by the spec but not exercised by the obvious tests; each is pinned by a test in the owning task:

1. A DSP stage returning more than `2 * frames` or fewer than `frames / 2` — the chain clamps to the input frame count (Task 1, Task 8 tests).
2. A claiming input plugin whose `open` returns `NULL` — fall through to the next plugin, then to symphonia (Task 10 tests).
3. A malformed `REPLAYGAIN_*` tag (`"abc"`, missing unit, peak above 1.0) — field stays `None` or peak clamps to 1.0 (Task 4 tests).
4. A vis plugin drawing outside the buffer bounds — `draw_rect` clips, never panics (Task 8 tests).
5. A library exporting the factory but returning a null table or bad `struct_size` — typed error, host keeps running (Task 5, Task 7 tests).
6. A silent file scanned for replay gain — `scan` returns `None`, player applies unity gain (Task 2, Task 11 tests).

---

### Task 1: `wa-dsp` stage chain

**Files:**
- Create: `crates/wa-dsp/src/chain.rs`
- Modify: `crates/wa-dsp/src/lib.rs` (re-export `DspStage`, `DspChain`, `GainStage`, `GainStageHandle`)
- Modify: `crates/wa-dsp/src/equalizer.rs` (`impl DspStage for Equalizer`)
- Test: `crates/wa-dsp/tests/chain.rs`

**Interfaces:**
- Consumes: `wa_core::AudioProcessor`, `wa_core::StreamFormat`, existing `Equalizer`/`EqualizerHandle`.
- Produces:
  - `pub trait DspStage: Send { fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize; fn reset(&mut self) {} }` — output capacity is at least `2 * input.len()` (frames × channels); returns frames written, bounded to `input_frames / 2 ..= 2 * input_frames`.
  - `pub struct DspChain { stages: Vec<Box<dyn DspStage>>, buf_a: Vec<f32>, buf_b: Vec<f32> }` with `pub fn new(stages: Vec<Box<dyn DspStage>>) -> Self` and `pub fn add(&mut self, stage: Box<dyn DspStage>)`; `impl AudioProcessor for DspChain` whose `reset` calls `reset` on every stage.
  - `pub struct GainStage { gain_milli_db: Arc<AtomicI32>, preamp_db: f32 }` with `pub fn new(handle: &GainStageHandle, preamp_db: f32) -> Self`; `pub struct GainStageHandle { gain_milli_db: Arc<AtomicI32> }` with `pub fn new() -> Self`, `pub fn set_gain_db(&self, db: f32)`, `pub fn gain_db(&self) -> f32`.
  - `impl DspStage for Equalizer` — copy `input` into `output`, then call the existing in-place `Equalizer::process`.

- [ ] **Step 1: Write the failing tests** in `crates/wa-dsp/tests/chain.rs`: a `GainStage` applies `gain_db + preamp_db` to a constant signal (gain 6.02 dB doubles amplitude, preamp 0); a stage returning `2 * frames` through a `DspChain` produces exactly `input_frames` frames written back (clamped, no truncation of the caller's buffer); a stage returning `frames / 2` silence-pads the remainder; two stages run in order (a gain stage then a "double every sample" stage); `DspChain::reset` calls each stage's `reset`.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-dsp --test chain`
Expected: FAIL — `DspStage`, `DspChain`, `GainStage` not defined.

- [ ] **Step 3: Implement `DspStage`, `DspChain`, `GainStage` in `crates/wa-dsp/src/chain.rs`.** `DspChain` ping-pongs between `buf_a`/`buf_b` (each sized `2 * block_frames * channels` samples, grown when a larger block arrives, never shrunk); stage 0 reads from `samples` and writes into `buf_a`, subsequent stages alternate; the final stage's output is clamped to the input frame count (truncate when longer, silence-pad when shorter) and written back into `samples`. `GainStage` multiplies by `10^((gain_db + preamp_db) / 20)` with `gain_db` read from the shared atomic on every `process` call. `impl AudioProcessor for DspChain` calls the chain and then `reset` delegates to stages.
- [ ] **Step 4: Implement `impl DspStage for Equalizer`** in `equalizer.rs` (copy input to output, then the existing in-place `process`). Re-export from `lib.rs`.
- [ ] **Step 5: Run the tests**

Run: `cargo test -p wa-dsp`
Expected: PASS (all existing `wa-dsp` tests plus the new chain tests).

- [ ] **Step 6: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-dsp: DspStage trait, DspChain and GainStage", {
  body: ["Stage chain with 2x-headroom scratch buffers and final-stage clamp to the input frame count."],
});
```

### Task 2: Loudness scan

**Files:**
- Create: `crates/wa-dsp/src/loudness.rs`
- Modify: `crates/wa-dsp/src/lib.rs` (re-export `loudness::{Loudness, scan, LoudnessError}`)
- Modify: `crates/wa-dsp/Cargo.toml` (add `wa-codec` as a dependency — `scan` consumes `&mut dyn Decoder`)
- Test: `crates/wa-dsp/tests/loudness.rs`

**Interfaces:**
- Consumes: `wa_codec::Decoder`, `wa_core::StreamFormat`.
- Produces: `pub struct Loudness { pub integrated_lufs: f32, pub true_peak: f32 }` (peak linear, `0.0..=1.0`) and `pub fn scan(decoder: &mut dyn Decoder) -> Result<Option<Loudness>, LoudnessError>`, returning `None` when no block passes the absolute gate (silence).

- [ ] **Step 1: Write the failing tests**: a test `Decoder` that generates a constant-amplitude sine at a given sample rate; silence → `scan` returns `Ok(None)`; a sine at amplitude 1.0 measures about 6.02 LU higher than the same sine at amplitude 0.5; a sine at amplitude 0.5 reports `true_peak` within 0.02 of 0.5; a DC-offset-only signal is gated out (absolute gate) and returns `None` or a low loudness.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-dsp --test loudness`
Expected: FAIL — `loudness` module not defined.

- [ ] **Step 3: Implement `loudness::scan`.** K-weighting: a shelf biquad followed by a high-pass biquad, coefficients computed from the published BS.1770/EBU R128 formulas scaled by the input sample rate (shelf G = 10^(3.99984385343/20), K = 0.99200216425). Blocks of 400 ms with 300 ms hop (75% overlap); per-block mean square of the K-weighted signal, gated at −70 LUFS absolute, then relative gate 10 LU below the ungated mean; integrated loudness = `−0.691 + 10 * log10(z)` over gated blocks (z = mean of block mean squares, with the BS.1770 channel weighting). True peak is the max absolute sample of the unweighted input (no oversampling in M6). Decode the whole stream in 4096-frame reads.
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-dsp`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-dsp: EBU R128-style loudness scan", {
  body: ["K-weighting, 400 ms blocks with 75% overlap, absolute and relative gating, true peak."],
});
```

### Task 3: 576-bin spectrum frames and a per-channel tap

**Files:**
- Modify: `crates/wa-dsp/src/analyser.rs` (add `SpectrumFrame`, `SpectrumAnalyser::frame()`)
- Modify: `crates/wa-audio/src/tap.rs` (publish interleaved samples, `channels()` accessor)
- Modify: `crates/wa-audio/src/engine.rs` (publish interleaved samples after processing; set the tap's channel count on open)
- Modify: `crates/wa-ui/src/app.rs` (feed `push_interleaved` from the tap with the tap's channel count)
- Test: `crates/wa-dsp/tests/analyser.rs`, `crates/wa-audio/tests/tap.rs` (extend)

**Interfaces:**
- Consumes: existing `SpectrumAnalyser`, `magnitude_spectrum`, `hann_window`.
- Produces:
  - `pub const SPECTRUM_BINS: usize = 576;` and `pub const WINDOW_SIZE: usize = 512;` in `wa-dsp`.
  - `pub struct SpectrumFrame { pub spectrum: [[f32; SPECTRUM_BINS]; 2], pub waveform: [[f32; SPECTRUM_BINS]; 2] }` — spectrum in dB (floor −90 dB), waveform is the last 576 samples per channel.
  - `SpectrumAnalyser::frame(&mut self) -> Option<SpectrumFrame>` — returns a frame once 512 samples per channel have accumulated; mono input duplicates into both channels. The existing `bands()` API is unchanged.
  - `VisualizationTap::channels(&self) -> u16` (default 2; the engine sets it from the open stream's format).

- [ ] **Step 1: Write the failing tests**: a 512-sample Hann-windowed sine at bin 10 produces a `SpectrumFrame` whose spectrum peaks near bin 10 of the interpolated 576-bin array; a constant waveform input produces `waveform[ch][i]` equal to the input sample; mono `push` still produces a frame with both channels equal.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-dsp --test analyser && cargo test -p wa-audio --test tap`
Expected: FAIL — `SpectrumFrame`/`frame`/`channels` not defined.

- [ ] **Step 3: Implement `SpectrumFrame` production** in `analyser.rs`: 512-point Hann FFT (reuse `magnitude_spectrum`), convert 257 magnitude bins to dB (floor −90), linearly interpolate to 576 bins; waveform = the most recent 576 input samples per channel (ring buffer of 576 per channel). Keep `bands()` computing from the same window as today.
- [ ] **Step 4: Change the tap to interleaved samples.** The engine publishes the processed interleaved samples instead of the mono average; the tap stores `channels: AtomicU16` set in `Engine::open` from `format.channels()`; the UI polls with `push_interleaved(samples, tap.channels())`.
- [ ] **Step 5: Run the tests**

Run: `cargo test -p wa-dsp -p wa-audio -p wa-ui`
Expected: PASS.

- [ ] **Step 6: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-dsp: 576-bin SpectrumFrame and per-channel tap", {
  body: ["SpectrumAnalyser produces [2][576] spectrum (dB, interpolated from a 512-point Hann FFT) and waveform; the visualization tap now publishes interleaved samples."],
});
```

### Task 4: ReplayGain tag reading

**Files:**
- Modify: `crates/wa-metadata/src/lib.rs` (add `ReplayGain` struct, `Tags::replay_gain`, extraction in `extract_tags`)
- Test: unit tests inside `crates/wa-metadata/src/lib.rs` (`extract_tags` is `pub(crate)`-reachable from the crate's own tests)

**Interfaces:**
- Consumes: `lofty::tag::{Tag, ItemKey}` (`ItemKey::ReplayGainTrackGain`, `ReplayGainAlbumGain`, `ReplayGainTrackPeak`, `ReplayGainAlbumPeak`).
- Produces:
  - `#[derive(Debug, Clone, Copy, Default, PartialEq)] pub struct ReplayGain { pub track_gain_db: Option<f32>, pub album_gain_db: Option<f32>, pub track_peak: Option<f32>, pub album_peak: Option<f32> }`
  - `pub replay_gain: ReplayGain` on `Tags`. Gain strings parse from the first whitespace-delimited token as a dB value (`"-12.34 dB"`, `"-12.34"`); peak strings parse as a linear value clamped to `0.0..=1.0`. Unparseable values leave the field `None`.

- [ ] **Step 1: Write the failing tests** in `crates/wa-metadata/src/lib.rs` tests: build `lofty::tag::Tag::new()`, `insert_text` the four `REPLAYGAIN_*` keys, run `extract_tags`, and assert `track_gain_db == Some(-12.34)`, `album_peak == Some(0.5)`; a tag with `"not-a-number"` leaves the field `None`; a peak of `"1.5"` clamps to `1.0`; a tag with no `REPLAYGAIN_*` keys yields `ReplayGain::default()`.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-metadata`
Expected: FAIL — `Tags::replay_gain` / `ReplayGain` not defined.

- [ ] **Step 3: Implement extraction.** Read each key with `tag.get_string(ItemKey::...)`; parse the first whitespace-delimited token with `str::parse::<f32>()`; reject non-finite values; clamp peaks to `0.0..=1.0`.
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-metadata`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-metadata: read REPLAYGAIN_* tags", {
  body: ["Track/album gain and peak extracted into Tags::replay_gain."],
});
```

### Task 5: `wa-plugin-api` — the ABI

**Files:**
- Create: `crates/wa-plugin-api/Cargo.toml`, `crates/wa-plugin-api/src/lib.rs`
- Create: `crates/wa-plugin-api/src/tables.rs` (the five tables + `HostServices`)
- Create: `crates/wa-plugin-api/src/validate.rs` (header/table validation)
- Modify: root `Cargo.toml` (workspace member)

**Interfaces:**
- Produces (all `#[repr(C)]`, function pointers as `Option<extern "C" fn>`):
  - `pub const ABI_VERSION: u16 = 0x0100;`
  - `pub struct Str { pub ptr: *const u8, pub len: u32 }`
  - `pub struct PluginHeader { pub abi_version: u16, pub struct_size: u32, pub id: Str, pub name: Str, pub description: Str }`
  - `pub struct InputPlugin { pub header: PluginHeader, pub extensions: Str, pub open: Option<extern "C" fn(path: Str) -> *mut c_void>, pub format: Option<extern "C" fn(handle: *mut c_void) -> InputFormat>, pub read: Option<extern "C" fn(handle: *mut c_void, buf: *mut i16, frames: u32) -> u32>, pub seek: Option<extern "C" fn(handle: *mut c_void, frame: u64) -> bool>, pub close: Option<extern "C" fn(handle: *mut c_void)> }`
  - `pub struct InputFormat { pub sample_rate: u32, pub channels: u16, pub frames: u64 }` (`frames == u64::MAX` means unknown).
  - `pub struct OutputPlugin { pub header: PluginHeader, pub open: Option<extern "C" fn(format: OutputFormat, services: *const HostServices) -> *mut c_void>, pub write: Option<extern "C" fn(handle: *mut c_void, samples: *const i16, frames: u32)>, pub flush: Option<extern "C" fn(handle: *mut c_void)>, pub close: Option<extern "C" fn(handle: *mut c_void)>, pub position: Option<extern "C" fn(handle: *mut c_void) -> u64> }`
  - `pub struct OutputFormat { pub sample_rate: u32, pub channels: u16, pub bits: u16 }`
  - `pub struct DspPlugin { pub header: PluginHeader, pub create: Option<extern "C" fn(services: *const HostServices) -> *mut c_void>, pub process: Option<extern "C" fn(instance: *mut c_void, samples: *mut i16, frames: u32, channels: u32, sample_rate: u32) -> u32>, pub destroy: Option<extern "C" fn(instance: *mut c_void)> }`
  - `pub struct VisPlugin { pub header: PluginHeader, pub create: Option<extern "C" fn(services: *const HostServices) -> *mut c_void>, pub render: Option<extern "C" fn(instance: *mut c_void, spectrum: *const f32, waveform: *const f32, services: *const HostServices)>, pub destroy: Option<extern "C" fn(instance: *mut c_void)> }`
  - `pub struct GeneralPlugin { pub header: PluginHeader, pub init: Option<extern "C" fn(services: *const HostServices) -> i32>, pub quit: Option<extern "C" fn()> }`
  - `pub struct HostServices { pub version: u16, pub struct_size: u32, pub log: Option<extern "C" fn(level: u8, msg: Str)>, pub get_setting: Option<extern "C" fn(key: Str, buf: *mut u8, cap: u32) -> i32>, pub set_setting: Option<extern "C" fn(key: Str, value: Str)>, pub clear: Option<extern "C" fn(r: u8, g: u8, b: u8, a: u8)>, pub draw_rect: Option<extern "C" fn(x: u32, y: u32, w: u32, h: u32, r: u8, g: u8, b: u8, a: u8)> }` — levels: `0 = error, 1 = warn, 2 = info, 3 = debug`.
  - Factory types and export names: `pub type InputFactory = unsafe extern "C" fn() -> *const InputPlugin;` (and `OutputFactory`, `DspFactory`, `VisFactory`, `GeneralFactory`); `pub const INPUT_EXPORT: &str = "wa_plugin_input";` (and `OUTPUT_EXPORT = "wa_plugin_output"`, `DSP_EXPORT = "wa_plugin_dsp"`, `VIS_EXPORT = "wa_plugin_vis"`, `GENERAL_EXPORT = "wa_plugin_general"`).
  - `pub fn validate_header(header: &PluginHeader, expected_size: usize) -> Result<(), PluginError>` — rejects `abi_version` whose major is not 1 or whose minor exceeds 0, and `struct_size < expected_size`. Per-table validators `validate_input`, `validate_output`, `validate_dsp`, `validate_vis`, `validate_general` also require every function pointer non-null.
  - `pub enum PluginError { UnsupportedVersion { abi_version: u16 }, StructTooSmall { struct_size: u32, expected: usize }, MissingFunction(&'static str), NullTable }` (thiserror).

- [ ] **Step 1: Write the failing tests**: build headers by hand — accept `abi_version 0x0100` with `struct_size == size_of::<InputPlugin>()`; reject `0x0101` (future minor), `0x0200` (next major), `0x000F` (major 0); reject `struct_size` one byte too small; reject a table with a null `read` pointer.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-plugin-api`
Expected: FAIL — crate does not exist yet.

- [ ] **Step 3: Implement the crate.** `tables.rs` defines the `#[repr(C)]` structs and factory types; `validate.rs` implements the checks; `lib.rs` re-exports. The crate has no dependencies and no `unsafe` in its own code (callers dereference the tables).
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-plugin-api`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-plugin-api: versioned C ABI for five plugin categories", {
  body: ["Header, input/output/DSP/vis/general tables, host services, version and struct_size validation."],
});
```

### Task 6: `plugins` config section and `replay_gain_album`

**Files:**
- Modify: `crates/wa-config/src/schema.rs` (add `plugins` field to `Config`, `PluginsConfig` struct, `replay_gain_album` on `PlaybackConfig`)
- Test: `crates/wa-config/tests/schema.rs` (extend)

**Interfaces:**
- Produces:
  - `pub struct PluginsConfig { pub safe_mode: bool, pub allowlist: Vec<String>, pub output: Option<String>, pub settings: BTreeMap<String, BTreeMap<String, String>> }` — `settings` maps plugin id → key/value pairs, used to seed host-services settings.
  - `pub replay_gain_album: bool` on `PlaybackConfig` (default `false`).
  - `Config::plugins: PluginsConfig` (serde `#[serde(default)]`).

- [ ] **Step 1: Write the failing tests**: `Config::default()` has `plugins.safe_mode == false`, empty `allowlist`, `output == None`, empty `settings`, and `playback.replay_gain_album == false`; a TOML document with `[plugins]` and `[plugins.settings."sample-dsp"]` round-trips through `toml` serialise/deserialise.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-config`
Expected: FAIL — `plugins` / `replay_gain_album` not defined.

- [ ] **Step 3: Implement the schema additions** following the existing `#[serde(default)]` pattern; add `use std::collections::BTreeMap;` and set defaults in the `Default` impls.
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-config`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-config: plugins section and replay_gain_album", {
  body: ["safe_mode, allowlist, output selection and per-plugin settings."],
});
```

### Task 7: `wa-plugin-host` discovery, loader and registry

**Files:**
- Create: `crates/wa-plugin-host/Cargo.toml` (deps: `wa-plugin-api`, `wa-config`, `libloading`, `thiserror`)
- Create: `crates/wa-plugin-host/src/lib.rs`
- Create: `crates/wa-plugin-host/src/discover.rs`
- Create: `crates/wa-plugin-host/src/loader.rs`
- Create: `crates/wa-plugin-host/src/registry.rs`
- Modify: root `Cargo.toml` (workspace member)

**Interfaces:**
- Produces:
  - `pub enum Category { Input, Output, Dsp, Vis, General }` with `pub fn prefix(&self) -> &'static str` (`in_`, `out_`, `dsp_`, `vis_`, `gen_`).
  - `pub struct DiscoveredPlugin { pub category: Category, pub path: PathBuf }` and `pub fn discover(root: &Path) -> Vec<DiscoveredPlugin>` — scans `root/<category>/` for files whose stem starts with the category prefix and whose extension is `.so`, `.dylib`, or `.dll`; results sorted by filename. A missing root yields an empty vec.
  - `pub struct LoadedPlugin { pub category: Category, pub id: String, pub name: String, pub path: PathBuf, pub(crate) table: TableRef }` and `pub enum TableRef { Input(*const InputPlugin), Output(*const OutputPlugin), Dsp(*const DspPlugin), Vis(*const VisPlugin), General(*const GeneralPlugin) }` — the validated table pointer into the loaded library; the `PluginHost` keeps `Vec<libloading::Library>` alive for its lifetime so the pointers stay valid while the host lives.
  - `pub struct PluginHost { /* keeps libloading::Library handles alive */ }` with `pub fn load_all(root: &Path, config: &PluginsConfig) -> PluginHost` and accessors `pub fn plugins(&self) -> &[LoadedPlugin]`, `pub fn by_category(&self, category: Category) -> Vec<&LoadedPlugin>`, `pub fn find(&self, category: Category, id: &str) -> Option<&LoadedPlugin>`.
  - `pub fn allowed(id: &str, config: &PluginsConfig) -> bool` — `true` when `safe_mode` is off or `id` is in `allowlist`. A plugin whose header `id` is empty falls back to its filename stem.
  - `pub enum HostError { Load(io::Error), MissingExport(String), NullTable, InvalidTable(PluginError) }` (thiserror).

- [ ] **Step 1: Write the failing tests**: `discover` on a tempdir with `input/in_foo.so`, `input/skip_me.so`, `dsp/dsp_bar.dylib`, `vis/vis_baz.dll` returns exactly the three prefixed files in sorted order; a missing root returns an empty vec; `allowed` returns `true` for everything when `safe_mode` is off, and only allowlisted ids when on.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-plugin-host`
Expected: FAIL — crate does not exist yet.

- [ ] **Step 3: Implement discovery and the loader.** `load_all` iterates `discover(root)`, opens each library with `libloading::Library::new`, resolves the category's factory export, calls it, validates the returned table via `wa_plugin_api::validate_*`, applies the safe-mode allowlist (skipped plugins are recorded in the host's `skipped` list with a reason), and stores `LoadedPlugin` entries. A load failure records a `HostError` and continues with the remaining plugins — it never aborts the host. `unsafe` is confined to the loader (document with `// SAFETY:` comments).
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-plugin-host`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-plugin-host: discovery, loading, registry, safe mode", {
  body: ["Category-prefixed discovery under plugins/<category>/, libloading with header validation, allowlist gating."],
});
```

### Task 8: `wa-plugin-host` adapters

**Files:**
- Create: `crates/wa-plugin-host/src/adapters.rs`
- Modify: `crates/wa-plugin-host/src/lib.rs` (re-export adapters)
- Modify: `crates/wa-plugin-host/Cargo.toml` (add `wa-core`, `wa-codec`, `wa-audio`, `wa-dsp`)
- Test: `crates/wa-plugin-host/tests/adapters.rs`

**Interfaces:**
- Consumes: `wa_plugin_api` tables, `wa_codec::Decoder`, `wa_audio::OutputSink`, `wa_dsp::DspStage`.
- Produces:
  - `pub struct PluginDspStage<'a> { table: &'a DspPlugin, instance: *mut c_void, scratch: Vec<i16> }` — `impl DspStage for PluginDspStage`: converts `input` to `i16` in `scratch` with `2 * frames` capacity, calls `table.process`, converts the returned frames back to `f32`, and clamps the returned count to `frames / 2 ..= 2 * frames`.
  - `pub struct PluginInputDecoder<'a> { table: &'a InputPlugin, handle: *mut c_void }` — `impl Decoder for PluginInputDecoder`: `format()` calls `table.format`; `read(out)` calls `table.read` into an `i16` scratch and converts to `f32`; `seek(frame, _mode)` calls `table.seek` and reports `Ok(frame)` or `CodecError`; `info()` builds `DecoderInfo` from the plugin id.
  - `pub struct PluginOutputSink<'a> { table: &'a OutputPlugin, handle: *mut c_void, scratch: Vec<i16> }` — `impl OutputSink for PluginOutputSink`: `open(config)` calls `table.open(OutputFormat { sample_rate: config.sample_rate, channels: config.channels, bits: 16 }, services)`; `start(source)` spawns a thread pulling `source.fill` and calling `table.write` with only the `written` frames; `stop()` joins the thread, calls `table.flush`, then `table.close`; `latency_frames()` returns `0`; `take_error()` returns `None`.
  - `pub struct PluginVis<'a> { table: &'a VisPlugin, instance: *mut c_void }` with `pub fn render(&self, spectrum: &[[f32; 576]; 2], waveform: &[[f32; 576]; 2])` — passes the arrays to `table.render` with a `HostServices` whose `draw_rect`/`clear` write into a host-owned `VisBuffer`.
  - `pub struct VisBuffer { pub width: u32, pub height: u32, pub pixels: Vec<u32> }` — RGBA32 pixels, `draw_rect` clips to bounds and never panics.

- [ ] **Step 1: Write the failing tests**: build fake tables with `unsafe extern "C" fn`s in the test crate — a DSP table whose `process` doubles the frame count (assert the adapter returns `2 * frames` clamped by the chain contract and the output samples are the plugin's values); an input table that returns a fixed `i16` pattern (assert `read` yields the corresponding `f32` values and `seek` failure surfaces as `Err`); a vis table whose `render` calls `services.draw_rect` outside the buffer (assert clipping, no panic, and the expected pixels set).
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-plugin-host --test adapters`
Expected: FAIL — adapters not defined.

- [ ] **Step 3: Implement the adapters.** All calls into plugin code are `unsafe` blocks with `// SAFETY:` comments; the host owns every buffer and every handle (handles closed before the library is unloaded). `PluginOutputSink::start` runs a dedicated thread; `stop` joins it before `flush`/`close`.
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-plugin-host`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-plugin-host: input/output/DSP/vis adapters", {
  body: ["Plugin tables adapted into Decoder, OutputSink, DspStage and vis dispatch with host-owned buffers."],
});
```

### Task 9: Sample plugins (five cdylibs)

**Files:**
- Create: `crates/wa-plugin-sample-input/{Cargo.toml,src/lib.rs}`
- Create: `crates/wa-plugin-sample-output/{Cargo.toml,src/lib.rs}`
- Create: `crates/wa-plugin-sample-dsp/{Cargo.toml,src/lib.rs}`
- Create: `crates/wa-plugin-sample-vis/{Cargo.toml,src/lib.rs}`
- Create: `crates/wa-plugin-sample-general/{Cargo.toml,src/lib.rs}`
- Create: `crates/wa-plugin-host/tests/sample_plugins.rs`
- Modify: root `Cargo.toml` (workspace members)

**Interfaces:**
- Each sample crate is `crate-type = ["cdylib", "rlib"]` and exports its category factory: `wa_plugin_input` / `wa_plugin_output` / `wa_plugin_dsp` / `wa_plugin_vis` / `wa_plugin_general`.
  - Input sample: decodes `.p16` — raw interleaved s16le stereo at 44.1 kHz, no header; `extensions = "p16"`.
  - Output sample: writes a 16-bit WAV file; the path comes from the `output_file` host setting (default `output.wav` in the current directory); the header is patched on `flush`/`close`.
  - DSP sample: gain effect reading `gain_db` from host services at `create` (default 0).
  - Vis sample: draws spectrum bars with `services.draw_rect`.
  - General sample: `init` logs via `services.log`, `quit` is a no-op.

- [ ] **Step 1: Write the failing integration test** in `crates/wa-plugin-host/tests/sample_plugins.rs`: build each sample crate with `cargo build -p <crate>` (subprocess, `CARGO_TARGET_DIR` respected), load the built cdylib with `libloading`, call its factory, validate the header (version `0x0100`, id present), and exercise: input decodes a written `.p16` fixture (assert frames read and sample values), DSP `process` applies the gain, vis `render` draws into a buffer, output writes a WAV file whose header is valid, general `init` returns `0`.
- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-plugin-host --test sample_plugins`
Expected: FAIL — sample crates do not exist yet.

- [ ] **Step 3: Implement the five sample plugins.** Each keeps plugin state in `Box` allocations behind the opaque handle; string tables are `static` byte arrays. The DSP sample reads `gain_db` via `services.get_setting` at `create` and caches it.
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-plugin-host --test sample_plugins`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("Sample plugins: input, output, DSP, vis, general", {
  body: ["Five cdylib reference implementations with integration tests loading the built libraries."],
});
```

### Task 10: Host integration in `wa-app` and `wa-player`

**Files:**
- Modify: `crates/wa-player/src/lib.rs` (`DecoderOpener` trait, `Player::start` gains an opener + replay-gain settings; `start_source` uses the opener)
- Modify: `crates/wa-player/Cargo.toml` (add `wa-dsp`, `wa-metadata`)
- Modify: `crates/wa-app/src/commands.rs` (plugin-aware decoder opener, plugin output selection, `plugins` command, chain install in `play`/`ui`)
- Modify: `crates/wa-app/Cargo.toml` (add `wa-plugin-host`, `wa-dsp`)
- Modify: `crates/wa-ui/src/app.rs` (`UiApp::new` no longer installs its own EQ processor; `UiApp::set_vis_plugin`)
- Test: `crates/wa-app/tests/plugins.rs`, `crates/wa-player/tests/player.rs` (extend)

**Interfaces:**
- Produces:
  - `pub trait DecoderOpener: Send + Sync { fn open(&self, path: &Path) -> Result<Box<dyn Decoder>, CodecError>; }` in `wa-player`, with `pub struct SymphoniaOpener` (wraps `wa_codec::open`).
  - `pub struct ReplayGainSettings { pub enabled: bool, pub album: bool, pub preamp_db: f32 }`.
  - `pub fn start(sink: Box<dyn OutputSink>, output: StreamFormat, opener: Arc<dyn DecoderOpener>, replay_gain: ReplayGainSettings, gain: GainStageHandle) -> Result<Self, PlayerError>` — `Player::start`'s new signature; update all call sites (`crates/wa-app/src/commands.rs` ×2, `crates/wa-player/tests/player.rs`, `crates/wa-ui/tests/app.rs`, `crates/wa-ui/tests/stall.rs`).
  - `pub struct PluginDecoderOpener { host: PluginHost, fallback: SymphoniaOpener }` in `wa-plugin-host`: tries loaded input plugins by file extension (sorted discovery order); a `NULL` `open` result falls through to the next plugin, then to the symphonia fallback.
  - `build_output` in `commands.rs`: when `config.plugins.output` names a loaded plugin output, build a `PluginOutputSink`; otherwise the existing cpal/NullSink path. `devices` lists plugin outputs alongside devices.
  - `winamp-rs plugins list`: discovers and loads plugins, prints category, id, name, and status (loaded / skipped (safe mode) / error).

- [ ] **Step 1: Write the failing tests**: `PluginDecoderOpener` with a fake input table whose `open` returns `NULL` falls through to the fallback (assert the fallback decoder is returned); with a table that opens, the plugin decoder is returned. `Player::start` with the new signature starts playback of a test WAV fixture (existing player tests updated).
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-player -p wa-app`
Expected: FAIL — `DecoderOpener` / new `Player::start` signature not present.

- [ ] **Step 3: Implement the opener and `Player::start` changes.** `start_source` opens via `self.opener` instead of `wa_codec::open` directly. `wa-app` builds a `PluginDecoderOpener` from `PluginHost::load_all(Paths::data_dir().join("plugins"), &config.plugins)` and passes it to `Player::start`.
- [ ] **Step 4: Implement the `plugins` command and chain install.** `play` installs a `DspChain` of plugin DSP stages (no EQ); `ui` installs `[GainStage, plugin DSP stages…, Equalizer stage]` and then creates `UiApp` without a processor install. `UiApp::new` drops its `set_processor` call and takes the `EqualizerHandle` (shared with the EQ stage in the chain) for its settings actions; `UiApp::set_vis_plugin` stores the loaded vis plugin for the visualization window.
- [ ] **Step 5: Run the tests**

Run: `cargo test -p wa-player -p wa-app -p wa-ui`
Expected: PASS.

- [ ] **Step 6: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("Host integration: plugin inputs, outputs, chain install, plugins command", {
  body: ["Player opens decoders through a DecoderOpener; wa-app loads plugins and installs a combined DspChain; UiApp no longer installs its own processor."],
});
```

### Task 11: Replay-gain application in the player

**Files:**
- Modify: `crates/wa-player/src/lib.rs` (`start_source` applies gain on track open; scan cache)
- Create: `crates/wa-player/src/replay_gain.rs` (pure `resolve_gain`)
- Test: `crates/wa-player/tests/replay_gain.rs`

**Interfaces:**
- Consumes: `wa_metadata::read_tags` (Task 4), `wa_dsp::loudness::scan` (Task 2), `GainStageHandle` (Task 1).
- Produces:
  - `pub fn resolve_gain(track_gain_db: Option<f32>, album_gain_db: Option<f32>, track_peak: Option<f32>, album_peak: Option<f32>, loudness: Option<&Loudness>, settings: &ReplayGainSettings) -> f32` — returns the total gain (dB) to apply: tag gain (track, or album when `settings.album`) or scan-derived gain (`−23 − integrated_lufs`); capped so the true peak never exceeds full scale: `gain = min(gain, −20 * log10(peak))`; `None` inputs and scan failure fall back to `0.0` (preamp still applies separately via the `GainStage`).
  - Player behaviour on track open: when `replay_gain.enabled`, read tags; if no gain tags are present, `loudness::scan` a second decoder opened via the opener (cached by `(path, size, mtime)`); set `gain_handle.set_gain_db(resolve_gain(...))`. Scan failure logs a warning and applies unity gain.

- [ ] **Step 1: Write the failing tests**: `resolve_gain` with a track gain of −6 dB and peak 0.5 returns −6 dB; with track gain +3 dB and peak 0.9 returns `min(3, −20*log10(0.9))` (peak cap); with `album: true` and only album gain present, uses the album value; with no tags and no loudness returns `0.0`; with loudness `integrated_lufs = −30` returns `−23 − (−30) = 7 dB` capped by peak.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-player --test replay_gain`
Expected: FAIL — `resolve_gain` not defined.

- [ ] **Step 3: Implement `resolve_gain` and the `start_source` hook.** The scan opens a second decoder via the opener, scans it, and caches `(path, size, mtime) -> Loudness` in the coordinator; the scan runs synchronously at track open (decode pass), as upstream does.
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-player`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("Player: per-track replay gain from tags or loudness scan", {
  body: ["Peak-capped gain resolution, scan fallback with an in-memory cache, unity gain on scan failure."],
});
```

### Task 12: Vis plugin dispatch in `wa-ui`

**Files:**
- Modify: `crates/wa-ui/src/app.rs` (`UiModel` gains `spectrum: SpectrumFrame`; `UiApp::set_vis_plugin`; visualization window renders via the plugin when set, else built-in bars)
- Modify: `crates/wa-ui/Cargo.toml` (add `wa-plugin-host`, `wa-dsp`)
- Test: `crates/wa-ui/tests/app.rs` (extend)

**Interfaces:**
- Consumes: `SpectrumFrame` (Task 3), `PluginVis` (Task 8).
- Produces: `UiApp::set_vis_plugin(&self, plugin: Arc<PluginVis>)`; `UiModel::spectrum: SpectrumFrame` updated from the tap alongside `bands`.

- [ ] **Step 1: Write the failing tests**: a fake vis table whose `render` calls `draw_rect` for each spectrum bar; after `set_vis_plugin`, the visualization window renders through the plugin (assert the `VisBuffer` pixels match the bars); with no plugin set, the built-in bars render as before.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-ui --test app`
Expected: FAIL — `set_vis_plugin` / `UiModel::spectrum` not defined.

- [ ] **Step 3: Implement the dispatch.** The UI polls the tap into `SpectrumAnalyser::frame()`, stores the `SpectrumFrame` in the model, and the visualization window calls `PluginVis::render` (into a host-owned `VisBuffer`) when a plugin is set, compositing the RGBA buffer; otherwise the existing bar rendering runs.
- [ ] **Step 4: Run the tests**

Run: `cargo test -p wa-ui`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-ui: render the visualization window through vis plugins", {
  body: ["SpectrumFrame from the tap feeds PluginVis; built-in bars remain the fallback."],
});
```

### Task 13: Legacy Winamp plugin feasibility study

**Files:**
- Create: `docs/architecture/legacy-plugin-study.md`

**Interfaces:**
- None (documentation only).

- [ ] **Step 1: Survey the upstream sources** (read-only): `Src/Winamp/IN2.H`, `OUT.H`, `DSP.H`, `VIS.H`, `GEN.H`, `ipc.cpp`, `wa_ipc.h`. Record the function-pointer surface per category, the `WM_WA_IPC` message count (234 `case` sites in `ipc.cpp`), and which messages a host would need to emulate.
- [ ] **Step 2: Assess 32-bit host-process feasibility**: i686 build of the host, message-only window, `WM_WA_IPC` emulation subset, HWND emulation for plugin dialogs, and which categories are feasible (DSP, vis, input, output; Wasabi service plugins out of scope).
- [ ] **Step 3: Write the study** with a go/no-go recommendation and an effort estimate; state that no binary-compatibility promise is made until prototyped against real plugins.
- [ ] **Step 4: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("docs: legacy Winamp plugin feasibility study", {
  body: ["IN2/OUT/DSP/VIS/GEN surface, WM_WA_IPC emulation subset, 32-bit host-process feasibility, go/no-go."],
});
```

### Task 14: Documentation

**Files:**
- Create: `docs/architecture/adr/0016-plugin-api.md`
- Modify: `docs/compatibility/feature-matrix.md` (DSP and plugin rows; replay gain moves from M7 to M6)
- Modify: `docs/development/conventions.md` (crate boundaries for `wa-plugin-api`/`wa-plugin-host`, `unsafe_code` exception for `wa-plugin-host`)
- Modify: `docs/project-status.md`, `README.md` (`plugins` command)

- [ ] **Step 1: Write ADR-0016** recording the plugin API implementation decisions (five vtables, host-owned buffers, versioning rule, in-process loading, safe-mode allowlist, legacy bridge deferred).
- [ ] **Step 2: Update the feature matrix and conventions** with the new crates and the M6 rows (DSP plugins, input/output/vis/general plugins, replay gain).
- [ ] **Step 3: Update project-status and README.**
- [ ] **Step 4: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("docs: ADR-0016, feature matrix, conventions for M6", {
  body: ["Plugin API decisions, new crate boundaries, replay gain now in M6."],
});
```

### Task 15: Verification gate, whole-branch review, merge

- [ ] **Step 1: Run the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 2: Fresh-context whole-branch review.** Dispatch a reviewer subagent on the `m6-dsp-plugins` branch diff; address every finding with a fix, re-run the gate after the last fix.
- [ ] **Step 3: Merge into `main`** and re-run the gate on `main` (fmt/clippy/tests). Delete the `m6-dsp-plugins` branch.
