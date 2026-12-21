# ADR-0014 — M4 ships the software rasteriser; the `wgpu` backend is deferred to M5

- **Status:** Accepted (amends [ADR-0008](0008-ui-rendering-winit-wgpu.md))
- **Date:** 2026-12-21

## Context

ADR-0008 decided on `winit` + `wgpu` with a CPU rasteriser behind the same canvas trait
as a fallback for tests and headless environments. M4 needed a working desktop interface
before skin loading (M5) existed, and the verification path mattered more than the GPU
path: the four classic windows had to be provable pixel-for-pixel in CI, where no display
and no GPU are available.

## Decision

M4 ships only the software rasteriser:

- `wa-ui` renders through the `Canvas` trait (`crates/wa-ui/src/canvas.rs`) and a CPU
  `SoftwareCanvas` (`crates/wa-ui/src/software.rs`).
- The winit host presents that framebuffer with `softbuffer` (0.4) — no GPU, no
  shaders, no texture atlas.
- The `wgpu` backend is not implemented. The `Canvas` trait and the retained `UiModel`
  are backend-agnostic, so the GPU backend can be added without changing any window
  code.

The decision is recorded here rather than in ADR-0008 because it changes the
implementation order, not the architecture: ADR-0008's choice of a software fallback
behind the same trait is what made this possible without rework.

## Trade-off

- **Gained:** deterministic, headless verification — reference-image tests for all four
  windows, snapshot rendering in CI, and a UI that runs in a VM or a display-less
  environment. Text rendering uses the embedded `font8x8` bitmap font, which matches
  the classic skin look well enough for the built-in skin.
- **Deferred:** GPU scaling, alpha-masked non-rectangular windows and texture-atlas
  sprite blits. Those belong to the skin work in M5 and to the `wgpu` backend that
  ADR-0008 planned. Until then, windows are opaque rectangles with the built-in skin's
  colours.
- **Risk accepted:** `softbuffer` has a single 0xAABBGGRR buffer per window; a window
  resize re-allocates the surface. This is acceptable for four small windows and is
  invisible at 60 Hz.

## Alternatives considered

- **Implement `wgpu` in M4** — the full backend would have doubled the rendering work
  (scene graph, atlas packing, shader pipelines, per-platform fallbacks) before any
  skin existed to render, and it could not have been verified in CI. Rejected for M4.
- **Skip the software backend and use `wgpu` only** — loses the headless verification
  path and the fallback ADR-0008 already called for. Rejected.
- **Use `egui` for a quick UI** — rejected in ADR-0008; the widget model fights
  pixel-exact skin geometry.

## Consequences

- The `Canvas` trait must stay backend-agnostic: no window code may assume a CPU
  framebuffer, and `softbuffer` stays confined to `host.rs`.
- Skin loading (M5) attaches to the same trait: sprites come from `.wsz` archives
  instead of the built-in palette, and the `wgpu` backend can then be evaluated against
  a real skin.
