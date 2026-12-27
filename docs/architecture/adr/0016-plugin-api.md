# ADR-0016 — Plugin API implementation

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Winamp's plugin system is five C ABIs — `IN2.H`, `OUT.H`, `DSP.H`,
`VIS.H`, `GEN.H` — with `WM_WA_IPC` as the host's public API. M6
wires native plugins end-to-end: a `wa-plugin-api` crate defines
versioned vtables, a `wa-plugin-host` crate discovers, loads and
adapts them into the host's existing traits (`Decoder`,
`OutputSink`, `DspStage`, `VisBuffer` dispatch), five sample
plugins exercise each category, and `wa-app`/`wa-player`/`wa-ui`
install them. A legacy Winamp binary-compatibility bridge is a
separate question, studied in
`docs/architecture/legacy-plugin-study.md` (32-bit host process,
`WM_WA_IPC` emulation, Wasabi service plugins out of scope).

## Decision

- **Five vtables, one ABI.** `wa-plugin-api` defines `#[repr(C)]`
  tables for input, output, DSP, vis and general plugins, each with
  a common `PluginHeader` (ABI version, `struct_size`, id, name,
  description) and a factory export (`wa_plugin_input`,
  `wa_plugin_output`, `wa_plugin_dsp`, `wa_plugin_vis`,
  `wa_plugin_general`). Plugin strings are UTF-8 `(ptr, len)` pairs.
- **Version negotiation.** Only ABI 1.0 (`0x0100`) exists in M6:
  the host accepts exactly `abi_version == 0x0100` with
  `struct_size >= size_of::<Table>()` and validates that required
  function pointers are present; malformed tables are rejected with
  typed errors and the host keeps running. The rule generalises to
  "same major, minor `<=` current" when a minor bump arrives.
- **Host-owned buffers everywhere.** Plugins never allocate host
  state and never retain pointers past the call. The DSP boundary
  converts `f32` ↔ the classic 16-bit layout; a stage may write
  between ½× and 2× its input frames, and the chain clamps the
  final stage to the input frame count, preserving the engine's
  in-place block contract. Vis plugins draw through host services
  into a host-owned `VisBuffer`; output plugins receive only real
  frames from the pull thread.
- **Host services reach DSP and output plugins.** `create`/`open`
  take a `*const HostServices` with `log`, `get_setting` and
  `set_setting`; plugin settings live in an in-memory map namespaced
  per plugin id, seeded from `plugins.settings`.
- **In-process loading.** `wa-plugin-host` is the sole
  plugin-loading crate (`libloading`); the only `unsafe` in the
  workspace beyond the wa-ui host module. Plugins run in-process
  with the host; a plugin fault can crash the application, as it
  did in upstream Winamp. Out-of-process execution is a design
  option only (safe mode), not implemented in M6.
- **Safe-mode allowlist.** `plugins.safe_mode` (default off) gates
  loading to `plugins.allowlist` (plugin file names without the
  extension); skipped plugins are reported, not loaded. The allowlist
  names the file because that is the only name the host knows before
  it opens the library: a plugin that is not listed never runs its
  code. `plugins.output` names the output plugin to
  use instead of the built-in cpal sink.
- **Chain composition.** One `DspChain` installed via
  `player.set_processor`, stage order `[GainStage, plugin DSP
  stages…, EQ stage]`. `GainStage` holds an `Arc<AtomicI32>`
  (milli-dB) so the player updates replay gain per track without
  rebuilding the chain. The chain runs on the decode thread; the
  RT callback only pulls from the ring.
- **Replay gain in M6.** Tag reading (`REPLAYGAIN_*` via lofty),
  a loudness scan (K-weighting, 400 ms blocks, absolute gate
  −70 LUFS, relative gate 10 LU, `−0.691 + 10·log10(z)`), and
  per-track application with a peak cap
  (`gain = min(gain, −20·log10(peak))`), scan fallback cached by
  `(path, size, mtime)`, unity gain on scan failure. This moves
  replay gain from the M7 placement in the feature matrix to M6.
- **Legacy bridge deferred.** Classic Winamp binary plugins are
  out of scope for M6; the feasibility study
  (`docs/architecture/legacy-plugin-study.md`) is conditional-go
  for a 32-bit host process, with no binary-compatibility promise
  until prototyped against real plugins.

## Consequences

- The host's existing traits (`Decoder`, `OutputSink`, `DspStage`)
  stay plugin-agnostic; plugin support is an adapter layer, not a
  rewrite of the audio path.
- Plugin authors target a single documented ABI with a version
  negotiation rule, instead of five upstream headers with
  HWND-based factories.
- In-process loading keeps plugin behaviour simple but makes a
  faulty plugin fatal to the application; safe mode is the
  mitigation, out-of-process execution is future work.
- The DSP chain's ½×–2× growth contract and the vis `[2][576]`
  contract are preserved at the plugin boundary, keeping a future
  legacy bridge possible.

## Alternatives considered

- **Out-of-process plugins in M6** — safer, but requires a
  process-management and IPC layer for every category; deferred
  behind the safe-mode design. Rejected for M6.
- **Sixth "Wasabi service" category** — the `api_service` system
  is a service registry, not a plugin category; out of scope.
  Rejected.
- **Binary compatibility in M6** — requires a 32-bit host process
  and `WM_WA_IPC` emulation; studied, deferred as an M8 stretch;
  not delivered in M8.
