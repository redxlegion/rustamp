# ADR-0007 — Plugin API: versioned C ABI vtables

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Extensibility is a defining Winamp property. Upstream has two plugin generations:

1. **Classic C ABI** (`Src/Winamp/IN2.H`, `OUT.H`, `DSP.H`, `VIS.H`, `GEN.H`): `__cdecl` structs of function pointers, undecorated exports (`winampGetInModule2`, `winampGetOutModule`, `winampDSPGetHeader2`, `winampVisGetHeader`, `winampGetGeneralPurposePlugin`), `HWND`/`HINSTANCE` handles, version constants (`IN_VER` 0x101, `OUT_VER` 0x10, `DSP_HDRVER` 0x20/0x22, `VIS_HDRVER` 0x101/0x102, `GPPHDR_VER` 0x10/0x11), and host services via `SendMessage(WM_WA_IPC)` (`Src/Winamp/ipc.cpp`, `wa_ipc.h`).
2. **Wasabi/Agave services** (`Src/Wasabi/api/service`): FOURCC-typed, GUID-identified services behind `Dispatchable` integer dispatch — a hand-rolled vtable that is not a stable C++ ABI.

Classic plugins are Windows-only and frequently 32-bit; nothing about them is portable.

## Decision

**Tier 1 — native API (committed, M6).** `wa-plugin-api` is a zero-dependency crate defining `#[repr(C)]` vtables for input, output, DSP, visualization and general-purpose plugins, plus a host-services vtable.

- Every table carries `abi_version` and `struct_size`; the host validates both before any call and rejects unknown versions/sizes with a typed error.
- The host owns all audio buffers. Plugins return counts; DSP stages may return ½×–2× input frames (preserving the classic contract). No cross-allocator frees; strings are UTF-8 `(ptr, len)` with documented lifetime (plugin-static or host-provided buffers).
- Discovery mirrors Winamp conventions where sensible (`plugins/<category>/` with category filename prefixes) so existing plugin folders stay meaningful.
- DSP and visualization plugins run in-process (real-time). Input/output plugins may run out-of-process in a safe mode so a crash cannot kill playback; a safe-mode allowlist is configurable.
- A sample plugin per category ships in-tree as the reference implementation and ABI test.

**Tier 2 — legacy Winamp bridge (study in M6, implementation stretch in M8).** A separate **32-bit Windows host process** owns a hidden message-only window, emulates the `WM_WA_IPC` subset, loads classic DLLs, and exchanges PCM/control with the Rust host over shared memory and named pipes. Plugins depending on Wasabi services (`gen_*`, `ml_*`) are out of scope. **No binary-compatibility promise until prototyped and tested against real plugins.**

**Tier 3 — WASM sandbox** for non-real-time general plugins: not committed; revisit if demand appears.

## Consequences

- Plugin authors get a small, documented, versioned ABI that works on all three platforms and does not inherit our dependency graph.
- We own ABI evolution: additive changes bump the minor version; breaking changes bump the major version and keep an N−1 shim while plugins migrate.
- Malformed vtables are an attack surface: validation, fuzzing and safe-mode are required (M6/M8).
- Legacy compatibility is explicitly a bounded, Windows-only project — not a promise.

## Alternatives considered

- **`abi_stable`** — Rust-to-Rust stable ABI, but heavy derive machinery, dormant maintenance (last release 2023), and no path for non-Rust plugins. Rejected.
- **WASM components (wasmtime + WIT)** — excellent sandbox and portability, but real-time DSP requires shared memory and host calls on the audio thread, and native rendering for visualisations is awkward; also a large runtime dependency. Deferred to Tier 3.
- **Reuse the classic ABI as our native ABI** — Windows-only, `HWND`-bound, and would force every plugin author into the legacy shape. Rejected for Tier 1; kept as the target of Tier 2.
