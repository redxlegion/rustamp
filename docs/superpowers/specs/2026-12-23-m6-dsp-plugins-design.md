# M6 — DSP and plugins: design

## Intent

Extensibility as a first-class, versioned API (roadmap M6 goal). Upstream
Winamp's plugin system is its defining property; ADR-0007 committed to a
native, versioned C ABI for input, output, DSP, visualization and
general-purpose plugins, with a host-services vtable and a legacy
Winamp binary-compatibility bridge deferred to a feasibility study.
M6 builds the native API end-to-end: a `DspStage` chain in `wa-dsp`,
replay-gain scanning and per-track application, a `wa-plugin-api` crate
defining five `#[repr(C)]` vtables, a `wa-plugin-host` crate that
discovers, loads, version-negotiates and dispatches plugins, five sample
plugins, and host integration for every category.

## Decisions (user, 2026-12-23)

- **All five categories wired.** Input plugins decode, output plugins
  play out, DSP plugins process, visualization plugins render, and
  general-purpose plugins load with host services. symphonia/cpal stay
  the built-in fallbacks, not the only paths.
- **Replay gain is full in M6:** EBU R128-style loudness scan in
  `wa-dsp`, `REPLAYGAIN_*` tag reading in `wa-metadata`, and per-track
  gain application in the player (scan fallback when tags are absent).
- **A sample plugin per category ships in-tree** as the reference
  implementation and ABI test (five `cdylib` crates).

## Builder-check rulings (2026-12-23)

A fresh builder reviewed this design and raised eight questions; all are
settled here as builder decisions:

1. **Growth vs. the in-place engine hook.** `AudioProcessor::process`
   stays in-place and the engine pushes the produced block. The
   `DspChain` runs each stage into a scratch buffer with 2× headroom
   (the growth contract holds at the stage boundary); the final stage's
   output is clamped to the input frame count — truncated when longer,
   silence-padded when shorter — before being written back into the
   block. Growth is observable in stage-level tests; the engine's
   block contract is preserved.
2. **Host services reach DSP/output plugins.** `create` and `open`
   take `*const HostServices`. Plugin settings live in an in-memory
   map namespaced per plugin id, seeded from a new config section
   `plugins.settings` (per-plugin key/value strings).
3. **Chain composition and per-track gain.** One `DspChain` installed
   via `player.set_processor`, stage order `[GainStage, plugin DSP
   stages…, EQ stage]`. `GainStage` holds an `Arc<AtomicI32>`
   (gain in milli-dB) so the player updates it per track without
   rebuilding the chain. `DspStage` gains a `reset(&mut self)` default
   no-op; plugin stages reset on `create`/`destroy` only.
   `UiApp::new` no longer installs its own EQ processor — `wa-app`
   builds the combined chain and installs it before `UiApp::new`.
4. **Stereo vis data.** The analysis tap publishes per-channel
   samples; `SpectrumFrame` carries `[2][576]` spectrum and waveform
   for each channel (mono sources duplicate into both). The UI's
   built-in bars use the louder of the two channels.
5. **Output-plugin lifecycle.** `open` on sink open; `write` receives
   only real frames (the pull thread converts `written` frames from
   `AudioSource::fill`; silence-padded regions and pauses produce no
   `write` calls); `flush` fires on `stop()` before `close`;
   `latency_frames()` returns `0` and `take_error()` returns `None`
   for plugin outputs (errors surface through `host_log`).
6. **Version negotiation.** The rule is generic — same major, minor
   `<=` current — but only ABI 1.0 (`0x0100`) exists in M6, so in
   practice exactly `0x0100` is accepted and `struct_size >=
   size_of::<Table>()` is required. N−1 support arrives with the
   first minor bump, when the layout grows by trailing fields and
   the host reads the prefix. Tests pin 1.0 accept, 1.1 and 2.0
   reject.
7. **Replay-gain peaks and scan failures.** Applied gain is capped
   so the true peak never exceeds full scale:
   `gain = min(requested, -20 * log10(peak))`. A failed scan falls
   back to unity gain (preamp still applies) with a warning. Scan
   results are cached in memory keyed by `(path, size, mtime)`.
8. **Input-plugin fallback.** A claiming plugin's `open` returning
   `NULL` falls through to the next plugin, then to symphonia;
   multiple claims resolve in discovery order (sorted filename).
   Plugin `seek` returning `false` is a `CodecError`; the adapter
   assumes accurate seeks and reports the requested frame.

## Approaches considered

### A. DSP + vis only, other categories defined but unwired (rejected)

Cheaper, and the ABI is defined once. Rejected by the user: input and
output plugins are the categories with the most leverage, and wiring
them is what makes the API real rather than declarative.

### B. All five vtables, host integration for all (chosen)

The host loads every category; input plugins are tried before symphonia
by extension, output plugins are selectable by config, DSP plugins run
in a `DspChain`, vis plugins render from the analysis tap, and
general-purpose plugins get lifecycle + host services. The cost is a
`wa-plugin-host` crate with five adapters; the benefit is that the API
is exercised end-to-end by sample plugins in every category.

### C. Reuse the classic `IN2.H`/`OUT.H`/`DSP.H`/`VIS.H`/`GEN.H` ABI as
the native API (rejected, ADR-0007)

Windows-only, `HWND`-bound, and undecorated exports with no versioned
struct sizes. The classic ABI is the target of the Tier 2 legacy
bridge, studied in M6, not the native API.

### D. Out-of-process input/output plugins (deferred)

ADR-0007 allows out-of-process input/output in a safe mode. M6 loads
all plugins in-process; safe mode is an allowlist, not a process
boundary. Out-of-process execution is a design note, not built.

## How it will be built

### `wa-plugin-api` — the ABI

A zero-dependency crate (`std` only) defining the tables. Every table
starts with a common header:

```rust
#[repr(C)]
pub struct PluginHeader {
    pub abi_version: u16,   // major << 8 | minor; current = 0x0100
    pub struct_size: u32,   // size of the whole table in bytes
    pub id: Str,            // (ptr, len), plugin-static, UTF-8
    pub name: Str,
    pub description: Str,
}
```

Strings are UTF-8 `(ptr, len)` pairs; plugin-static strings live for
the library's lifetime and the host copies them before unloading.
Function pointers are `extern "C"`; the host validates `abi_version`
and `struct_size` before any call:

- `abi_version` is accepted when `major == 1 && minor <= 0` (same
  major, no future minor). A future minor adds fields at the end of a
  table; the host reads only the prefix it knows.
- `struct_size` must be at least `size_of::<Table>()` for the version
  claimed; a smaller size, a null required function pointer, or an
  unknown major is rejected with a typed `PluginError` — no UB, no
  crash of the host.

Factory exports (undecorated, `extern "C"`, one per category):

| Export | Returns |
|---|---|
| `wa_plugin_input` | `*const InputPlugin` |
| `wa_plugin_output` | `*const OutputPlugin` |
| `wa_plugin_dsp` | `*const DspPlugin` |
| `wa_plugin_vis` | `*const VisPlugin` |
| `wa_plugin_general` | `*const GeneralPlugin` |

**Input table.** `extensions: Str` (NUL-separated list, plugin-static),
`open(path: Str) -> *mut c_void` (opaque handle, `NULL` on failure),
`format(handle) -> InputFormat` (sample rate, channels, total frames
or `u64::MAX` when unknown), `read(handle, buf: *mut i16, frames: u32)
-> u32` (frames read; `0` at end of stream), `seek(handle, frame: u64)
-> bool`, `close(handle)`. The plugin decodes to 16-bit PCM; the host
adapter converts to `f32`.

**Output table.** `open(format) -> *mut c_void`, `write(handle,
samples: *const i16, frames: u32)`, `flush(handle)`, `close(handle)`,
`position(handle) -> u64`. The host adapter pulls from an
`AudioSource`, converts `f32` to `i16` in a host-owned scratch buffer,
and calls `write` from a dedicated thread.

**DSP table.** `create() -> *mut c_void` (module instance),
`process(instance, samples: *mut i16, frames: u32, channels: u32,
sample_rate: u32) -> u32`, `destroy(instance)`. The host guarantees
the samples buffer has `2 * frames` capacity; the stage writes in
place and returns the number of frames to actually use, between
`frames / 2` and `2 * frames` (the classic growth contract). The host
adapter converts `f32` to `i16` and back at the boundary.

**Vis table.** `create() -> *mut c_void`, `render(instance, spectrum:
*const f32 /* [2][576] */, waveform: *const f32 /* [2][576] */,
services: *const HostServices)`, `destroy(instance)`. The plugin draws
through `HostServices::draw_rect` / `clear` into a host-owned RGBA
buffer; the host composites it into the visualization window.

**General table.** `init(services: *const HostServices) -> i32` (`0`
on success), `quit()`. Lifecycle only in M6.

**Host services.** `HostServices` carries `version` and `struct_size`
plus `log(level, msg)`, `get_setting(key, buf, cap) -> i32`,
`set_setting(key, value)`, and the vis draw primitives. Settings are
an in-memory map namespaced per plugin id.

### `wa-dsp` — stage chain, loudness, spectrum frames

- `DspStage` trait: `process(&mut self, input: &[f32], output:
  &mut [f32], format: StreamFormat) -> usize` — host-owned buffers,
  output capacity at least `2 * input.len() / channels` frames, returns
  frames written, bounded to `input_frames / 2 ..= 2 * input_frames`.
- `DspChain`: an ordered `Vec<Box<dyn DspStage>>` with preallocated
  scratch buffers, implementing `AudioProcessor` (the engine's
  in-place hook). Stages run sequentially on the decode thread; no
  allocation after construction.
- `GainStage`: applies a settable gain (dB) plus preamp (dB) as a
  `DspStage`; the player sets the gain on track change.
- `Equalizer` implements `DspStage` (copy input to output, process in
  place), so EQ lives in the same chain as plugin stages.
- Loudness scan: `loudness::scan(decoder) -> Loudness` — K-weighting
  (shelf + RLB high-pass biquads), 400 ms blocks with 75% overlap,
  absolute gate at −70 LUFS, relative gate 10 LU below the ungated
  mean, integrated loudness against a −23 LUFS target, and a plain
  (non-oversampled) true-peak measurement. Scan is a library function
  over any `wa_codec::Decoder`.
- `SpectrumFrame`: the analyser produces `[2][576]` spectrum (dB
  magnitudes from a 512-point Hann FFT, linearly interpolated from 257
  bins to 576) and `[2][576]` waveform (the last 576 samples per
  channel). The `VisualizationTap` publishes it alongside the existing
  band data; vis plugins consume it on the UI thread.

### `wa-plugin-host` — discovery, loading, dispatch

- **Discovery.** `data_dir/plugins/<category>/` — `input`, `output`,
  `dsp`, `vis`, `general`. Only files whose name carries the category
  prefix (`in_`, `out_`, `dsp_`, `vis_`, `gen_`) and the platform
  extension (`.so` / `.dylib` / `.dll`) are candidates.
- **Loading.** `libloading` opens the library, resolves the factory,
  validates the table (version, `struct_size`, required pointers),
  and registers the plugin under its header `id` (filename stem as
  fallback). Load failures are typed errors, never panics.
- **Safe mode.** Config `plugins.safe_mode: bool` (default `false`)
  and `plugins.allowlist: Vec<String>` (plugin ids). When safe mode
  is on, only allowlisted ids load; others are skipped with a logged
  reason. When off, all discovered plugins load.
- **Adapters.**
  - `PluginInputDecoder` implements `wa_codec::Decoder` (16-bit to
    `f32` conversion, seek passthrough).
  - `PluginOutputSink` implements `wa_audio::OutputSink` (pull thread,
    `f32` to `i16` conversion, host-owned scratch).
  - `PluginDspStage` implements `DspStage` (boundary conversion,
    growth contract enforced: a stage returning outside
    `frames / 2 ..= 2 * frames` is clamped and logged).
  - `PluginVis` dispatches `SpectrumFrame`s through the vis table
    with host-services draw primitives.

### Host integration

- **Input.** `wa-app` opens decoders through a helper that tries
  loaded input plugins by file extension first, then falls back to
  `wa_codec::open` (symphonia).
- **Output.** Config `plugins.output: Option<String>` (plugin id)
  selects a plugin output; absent means the cpal/NullSink path as
  today. `winamp-rs devices` lists plugin outputs alongside devices.
- **DSP.** `wa-app` builds a `DspChain` from loaded DSP plugins (plus
  the EQ stage in the UI path and the `GainStage` for replay gain)
  and installs it via `player.set_processor`. Plugin stages are
  static after load; runtime load/unload is out of scope.
- **Vis.** The visualization window renders through the first loaded
  vis plugin when one is present, falling back to the built-in bars.
- **Replay gain.** On track open, when `playback.replay_gain` is set:
  read `REPLAYGAIN_TRACK_GAIN` / `REPLAYGAIN_ALBUM_GAIN` (and peaks)
  via `wa-metadata`; if tags are absent, scan the file and compute
  the gain; set the `GainStage` gain (track gain, or album gain when
  `playback.replay_gain_album` is set) plus the configured preamp.
  Scans run synchronously at open (decode pass), as upstream does.

### Sample plugins

Five `cdylib` crates under `crates/`, each `crate-type =
["cdylib", "rlib"]`:

| Crate | Behaviour |
|---|---|
| `wa-plugin-sample-input` | Decodes `.p16`: raw interleaved s16le stereo at 44.1 kHz |
| `wa-plugin-sample-output` | Writes 16-bit WAV to a file (path from the `output_file` setting, default `output.wav` in the data dir) |
| `wa-plugin-sample-dsp` | Gain effect reading `gain_db` from host services (default 0) |
| `wa-plugin-sample-vis` | Draws spectrum bars via host-services draw primitives |
| `wa-plugin-sample-general` | `init` logs via host services; `quit` is a no-op |

### Legacy Winamp plugin feasibility study

`docs/architecture/legacy-plugin-study.md`: survey of `IN2.H`,
`OUT.H`, `DSP.H`, `VIS.H`, `GEN.H`, `ipc.cpp` and `wa_ipc.h`
(234 `case` sites in `ipc.cpp` alone), 32-bit host-process
feasibility (i686 build, message-only window, `WM_WA_IPC` emulation
subset), which categories are feasible (DSP/vis/input/output; Wasabi
service plugins out), go/no-go recommendation and effort estimate.
No code; no binary-compatibility promise until prototyped.

## Left to the builder

- Exact `InputFormat` / `OutputFormat` struct layouts and the
  `HostServices` draw-primitive signatures.
- Whether `DspChain` scratch buffers are sized for the maximum block
  the engine produces, and how `PluginDspStage` handles a stage that
  returns more than `2 * frames` (clamp, as above).
- The scan's biquad coefficients (K-weighting shelf/high-pass at the
  input sample rate) and block/gate constants.
- `wa-plugin-host` crate layout and the `plugins` CLI command shape.
