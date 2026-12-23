# ADR-0008 — UI rendering: winit + wgpu with a purpose-built skin renderer

- **Status:** Accepted (implemented in M4 with the software rasteriser; the `wgpu` backend shipped in M5 — see [ADR-0015](0015-wgpu-and-modern-skin-subset.md))
- **Date:** 2026-12-20

## Context

The UI must recreate the classic Winamp experience — pixel-exact skinned windows (main, equalizer, playlist editor, visualisation), non-rectangular/alpha windows, snapping/docking/shading, multiple independent windows — while remaining pure Rust and cross-platform. Upstream achieves this twice: classic skins via GDI (`Src/Winamp/draw*.cpp`) and modern skins via the portable Wasabi toolkit (`Src/Wasabi/api/{skin,wnd,wndmgr}` with `win32` and `osx` window backends).

The brief requires a "completely Rust-based application", so webview/hybrid toolkits are out.

## Decision

- **Windowing:** `winit` 0.30 (Wayland, X11, Win32, Cocoa).
- **Rendering:** `wgpu` 31 with a small retained scene graph purpose-built for skin rendering: sprite blits from a texture atlas, nine-slice/tiled regions, bitmap-font text, alpha masks for non-rectangular windows, integer scaling for DPI.
- **Text:** `cosmic-text` 0.19 for TrueType UI text; a bitmap-font path renders classic skin fonts (`text.bmp`, `numbers.bmp`, `nums_ex.bmp`, `gen.bmp`).
- **Software fallback:** a CPU rasteriser behind the same canvas trait, used for screenshot tests and for environments without a usable GPU.
- **Architecture:** the UI is a consumer of `wa-player`'s command/event channels; it never touches the audio path directly. Long operations (library queries, skin loading) run off the UI thread and report progress as events.
- **Non-skin dialogs** (preferences, library views) use the same canvas/scene-graph primitives; no second UI framework is introduced.

## Consequences

- Full control over pixel fidelity, alpha and window behaviour — the only way to reproduce classic skins faithfully in pure Rust.
- Significant engineering cost in M4–M5 (scene graph, atlas packing, hit-testing, snapping, text layout).
- GPU backend differences (Wayland compositors, older GPUs, headless CI) require the software fallback and per-platform testing.
- Multiple windows and transparency depend on platform capabilities; behaviour is documented per platform rather than assumed.

## Alternatives considered

- **`egui`** — fastest path to a functional UI, but immediate-mode layout and its widget model fight pixel-exact skinned windows, region hit-testing and per-window skin geometry. Rejected as the primary framework; may be reconsidered for non-skin dialogs if the custom primitives prove too costly.
- **Slint** — declarative and Rust-native, but its layout system does not express classic skin geometry well. Rejected.
- **Tauri / webview** — excellent skin fidelity via CSS/canvas, but ships a browser engine and violates the pure-Rust requirement. Rejected.
- **Qt via `cxx-qt`** — mature widgets, but a large C++ dependency and a build/packaging burden on all three platforms. Rejected.
- **Reuse Wasabi's design wholesale** — its XML model and widget set are a useful reference (see ADR-0011), but porting a C++ toolkit is out of scope.
