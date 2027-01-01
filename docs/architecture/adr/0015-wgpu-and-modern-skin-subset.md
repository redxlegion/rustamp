# ADR-0015 — M5 ships the `wgpu` backend and a static modern-skin subset

- **Status:** Accepted (amends [ADR-0008](0008-ui-rendering-winit-wgpu.md), [ADR-0011](0011-skin-format-support.md) and [ADR-0014](0014-software-rasteriser-first.md))
- **Date:** 2026-12-22

## Context

ADR-0014 deferred the `wgpu` backend to M5, where skin loading exists.
M5 delivers both: `wa-skin` reads `.wsz`/`.zip`/`.wal` archives, classic
and modern skins, and `wa-ui` renders classic sprites and modern
backgrounds, with a `wgpu` backend (`GpuCanvas`) alongside the software
rasteriser.

## Decision

1. **The `wgpu` backend ships in M5.** `wa-ui` now depends on `wgpu`
   31 and `pollster` (the same "only `wa-ui`" rule as `winit`/`softbuffer`).
   Draw calls are batched into a `QuadBatch` and sprites are packed into a
   content-addressed atlas; `GpuCanvas::render` uploads dirty textures and
   presents one frame. The host tries `GpuContext::try_acquire(display)` once
   at startup, with the event loop's display handle, so the GPU can create a
   surface for a window; any failure (no adapter, surface error) falls back
   to the software canvas for all windows, permanently. CI has no GPU, so the
   CPU-side core (`QuadBatch`, `Atlas`) is headless-tested and the on-screen
   `GpuCanvas` path is verified manually.

   The adapter is chosen for the surface that presents, not at startup: the
   adapters are enumerated on their own and each one is asked about the
   surface on its own, and the device is created from the adapter that can
   present to it — a surface is validated against the adapter of its device,
   so the two have to be one and the same. A hybrid machine (an integrated
   GPU that cannot present, a discrete GPU that can) therefore lands on the
   adapter that works. The adapters are not requested with
   `compatible_surface`: that asks the driver about every adapter in one go,
   and a driver that cannot present to the window can block in that call.
   The host then waits for a frame that never comes, and no window appears.
   An adapter that cannot present is skipped, and an adapter that cannot
   present at all leaves the windows on the software canvas.

   The backends are tried in order: Vulkan first, then OpenGL. The two
   drivers of one machine behave differently — a Vulkan driver that cannot
   present to a window on Wayland while the OpenGL driver can — and the
   order decides which one the windows use. A software rasterizer (an
   adapter of the type "cpu", such as Mesa's `llvmpipe`) is the last of all
   adapters, but it is a real path: it draws the windows on the CPU through
   the driver, with the shaders the software canvas does not have. The
   user can ask for one backend of the GPU — `--backend vulkan` or
   `--backend gl` — which keeps the other out of the way.

   The GPU canvas of a window is built on a worker thread, and the main
   thread waits ten seconds for it. The driver builds the surface, the
   swapchain and the pipeline when the canvas is created, and it can block
   in any of them; a canvas that does not arrive in time is given up on and
   the window is painted with the software canvas. A frame that takes more
   than two seconds is treated the same way. The user can also ask for a
   backend: `--backend software` never touches the GPU at all.

   A GPU failure never aborts the process. `Surface::configure` runs inside a
   validation error scope and the device carries an uncaptured-error handler,
   so a surface or driver failure becomes an error the host sees, and the
   host falls back to the software canvas permanently, as described above.

   The queue writes the vertex buffer, so the buffer carries `COPY_DST` as
   well as `VERTEX`: wgpu rejects a write into a buffer that is not a copy
   destination, and that rejection is a validation error, which the
   uncaptured-error handler turns into a permanent fallback to the software
   canvas. The usage flags are checked by a test that runs the real write
   against wgpu's noop backend, which validates exactly as a real adapter
   does, so CI catches the mistake without a GPU.

   Each window has exactly one `wgpu::Surface`. It is created with the
   window's first GPU frame and kept for the rest of the window's life; a
   resize reconfigures that surface instead of building a new one. The
   surface owns the window handle (an `Arc<Window>` handed to
   `SurfaceTarget::from_window_without_display`), so the window outlives the
   surface without a self-reference. A surface per frame means a new Vulkan
   surface, swapchain, shader module, render pipeline, sampler and atlas
   texture per frame, and that churn wedges the presentation path on some
   drivers. The atlas and the shape mask are uploaded only when their
   content changed, and the vertex buffer is grown in place.
2. **Modern skins are a static subset (backdrop model).** `skin.xml` +
   the first window XML: the first `<Background>` and static `<Image>`
   elements are decoded (BMP/PNG); `<Script>`/`.m` elements set
   `scripts_ignored` with a defect. A modern skin supplies background art;
   classic windows draw on top, so transport stays fully interactive.
   Modern skins never drive widgets; the Maki VM stays out of scope
   (ADR-0011).
3. **Classic skins render background sprites, sprite fonts and window
   masks.** `pledit.txt`/`viscolor.txt` are parsed tolerantly; sprite
   fonts come from `text.bmp`/`numbers.bmp`/`nums_ex.bmp` using the
   upstream `getXYfromChar` cell mapping; `*.bmpskn` window masks use
   the magenta transparency key (`0xFF00FF` — the community convention;
   no `bmpskn` literal exists in the upstream sources, so this is
   recorded as an assumption with a per-asset fallback). Per-element
   control sprites (transport buttons, sliders, toggles) are not yet
   wired: controls draw from the palette over the background sprite.
4. **Skin switching is live.** `UiApp::request_skin_load` parses on a
   worker thread; `poll_skin_loads` swaps the `Arc<ActiveSkin>` atomically.
   A failed load keeps the current skin and reports a defect. The initial
   skin is `--skin PATH`, or the generated embedded default
   (`scripts/gen-skins.py` → `fixtures/skins/default.wsz`).

## Trade-off

- **Gained:** real third-party classic skins render with background
  sprite art, sprite fonts and window masks; modern skins show their
  background art; skin changes never interrupt playback.
- **Deferred:** Maki scripts, modern widgets, gen-plugin skins, skin
  editing, and non-rectangular windows on alpha-less platforms (the
  softbuffer host ignores shapes). The `.bmpskn` magenta key is an
  unverified assumption — a mask without a magenta key is treated as
  fully opaque, so a wrong key degrades to a rectangular window rather
  than a broken skin.
- **Risk accepted:** the `GpuCanvas` path is not covered by CI (no GPU);
  its headless core is unit-tested and the surface path is verified
  manually. A mid-run GPU failure falls back to software permanently.

## Alternatives considered

- **Software-only in M5** — rejected: the `wgpu` backend was the point
  of the skin milestone (atlas sprite blits, alpha masks).
- **Full modern-skin fidelity (Maki VM)** — rejected in ADR-0011;
  remains out of scope.
- **Modern skins driving widgets** — rejected: without the Maki VM,
  modern window layouts cannot be evaluated; the backdrop model keeps
  classic windows interactive.

## Consequences

- `wa-skin` depends only on `zip`, `roxmltree` and `thiserror`; `wgpu`
  and `pollster` stay in `wa-ui`.
- The `Canvas` trait keeps `clear_transparent`/`apply_shape`; the
  software backend implements both, the GPU backend composites the
  shape as a texture in the shader.
- ADR-0008's `wgpu` plan is now implemented; ADR-0014's deferral is
  closed by this ADR.
