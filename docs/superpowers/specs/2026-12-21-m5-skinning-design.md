# M5 — Skinning: design

- **Date:** 2026-12-21
- **Status:** Approved approach (user decision, 2026-12-21); design pending builder check
- **Builds on:** ADR-0001 (clean room), ADR-0008 (winit + wgpu + canvas trait),
  ADR-0011 (classic full fidelity; modern subset; Maki out of scope),
  ADR-0014 (software rasteriser first; `wgpu` deferred)

## Intent

M4 shipped a working interface on a built-in palette skin. M5 makes skins real:
classic `.wsz` skins render with their own BMP sprite artwork, skin fonts and
window-shape masks; a static subset of modern (Wasabi XML) skins renders as a
static picture with labels; a `wgpu` backend joins the software rasteriser
behind the existing `Canvas` trait; and the built-in skin becomes a generated
classic-format `.wsz` authored by us. Skin loading never interrupts playback
and a defective skin falls back to the built-in skin with a reported defect
instead of a panic.

## Decisions (user, 2026-12-21)

| Question | Decision |
|---|---|
| Rendering backend | `wgpu` backend in M5, alongside the software rasteriser |
| Modern (Wasabi XML) skins | Static subset in M5 (layout, images, colours, fonts, labels); scripts ignored with a visible warning |
| Default skin | Authored as a generated `.wsz` fixture (BMPs + `pledit.txt` built by a script, checked in); `ui --skin PATH` loads any user skin |
| Modern skin runtime | **Backdrop**: a modern skin supplies background art; classic windows draw on top. Transport stays fully interactive; modern skins never drive widgets. |
| Skin switching | **Live**: skins parse on a worker thread and swap atomically without interrupting playback. |

## Builder-check rulings (2026-12-21)

A fresh builder check on this design surfaced six plan-changing questions.
Rulings, recorded so the plan does not re-open them:

1. **Sprite → atlas quad.** `Canvas::blit` carries no atlas identity, and
   `ScaledCanvas::blit` currently decomposes every sprite into per-pixel
   `fill_rect`/`blend_rect` calls, so a GPU backend would never see a sprite
   at scale > 1. Ruling: `ScaledCanvas::blit` scales the sprite once
   (nearest-neighbour) and blits once; `GpuCanvas` content-addresses sprites
   (hash of pixels) into a growable atlas, uploading on first use. The
   `Canvas` trait is unchanged for blits.
2. **Modern skin runtime.** Backdrop model (above): modern skins render as
   background art behind the classic windows. A modern skin whose root
   layout contains no usable background image is reported unsupported and
   the current skin is kept.
3. **Window-shape masks.** The trait gains two operations:
   `clear_transparent()` (surface starts transparent) and
   `apply_shape(&Shape)` (pixels outside the shape become transparent).
   `SoftwareCanvas` implements both directly; `GpuCanvas` composites the
   shape as a texture in the shader; the `softbuffer` host ignores shapes
   (opaque windows) — a recorded limitation, not a silent one. `*.bmpskn`
   pixels equal to the transparency key (magenta `0xFF00FF`, to be verified
   against upstream) mark transparent shape pixels.
4. **Render signatures and fallback.** Window render functions take a new
   `wa_ui::ActiveSkin` — the palette `Skin` plus optional
   `Arc<wa_skin::ClassicSkin>` and optional `Arc<wa_skin::ModernSkin>`
   (backdrop). Per-asset fallback: each draw site checks sprite presence;
   a missing sprite falls back to palette drawing for that element. A skin
   whose `main.bmp` is not the fixed `MAIN_WINDOW_SIZE` geometry is a defect
   and that window falls back to the palette skin. `host::draw_window` and
   `render_snapshot` take `&ActiveSkin`.
5. **Live switching.** `UiApp::load_skin(path)` parses on a worker thread;
   the host polls completed loads and swaps the `Arc<ActiveSkin>` atomically.
   The host cycles through skins in the configured skins directory on a
   keyboard shortcut (exact key decided in the plan). `--skin PATH` sets the
   initial skin. A failed load keeps the current skin and logs the defect.
6. **GpuCanvas lifecycle and headless testing.** One global
   `wgpu::Instance`/`Device`/`Queue` shared by all windows; a `wgpu::Surface`
   per winit window. The backend is tried once globally at first window
   creation; failure falls back to `softbuffer` for all windows with a
   warning. A mid-run present/configure error drops to software permanently.
   Headless tests cover a CPU-only `QuadBatch` (quad recording without a
   device) and atlas packing; on-screen `wgpu` behaviour is verified by
   manual run and recorded as such.

## Goals

1. **`wa-skin` crate** — new workspace crate:
   - Archive reading for `.wsz` / `.zip` / `.wal` (all ZIP): deflate only,
     case-insensitive entry lookup, path-traversal rejection, entry-count and
     uncompressed-size limits (zip-bomb guard).
   - BMP decoding (uncompressed 24/32-bit, bottom-up or top-down), bounds-checked.
   - `pledit.txt` and `viscolor.txt` parsing (tolerant: unknown keys ignored,
     malformed lines reported as defects, not errors).
   - A sprite atlas builder: every BMP in the skin becomes addressable sprites
     by classic name (`main`, `cbuttons`, `titlebar`, `playpaus`, `posbar`,
     `volume`, `balance`, `monoster`, `shufrep`, `text`, `numbers`, `nums_ex`,
     `gen`, `genex`, `eqmain`, `eq_ex`, `pledit`, …).
   - Classic layout model: window sizes and sprite offsets taken from the
     upstream `draw_*.cpp` geometry (read-only reference), encoded as a table
     in `wa-skin`, not scattered through window code.
   - Window-shape masks from `*.bmpskn` BMPs (see open detail below).
2. **Skin-driven rendering in `wa-ui`** — windows render from skin sprites when
   a skin is active:
   - Sprite blits for backgrounds, buttons, sliders, title bars.
   - Skin sprite fonts: `text.bmp` (gen text), `numbers.bmp` / `nums_ex.bmp`
     (time display), `gen.bmp` / `genex.bmp` (window text). Glyph tables are
     extracted from the BMPs by the classic layout rules.
   - `pledit.txt` drives playlist colours/fonts; `viscolor.txt` drives the
     visualisation palette.
   - Window render functions take `wa_ui::ActiveSkin` (palette `Skin` plus
     optional classic sprites and optional modern backdrop). Per-asset
     fallback: a missing sprite falls back to palette drawing for that
     element, so every M4 window keeps working with no skin loaded.
3. **`wgpu` backend** — a `Canvas` implementation backed by a texture atlas and
   instanced quads:
   - `GpuCanvas` batches `fill_rect` / `blend_rect` / `blit` / `draw_text`
     calls into quads, uploads atlas textures, and presents through a
     `wgpu::Surface` owned by the winit host.
   - The host uses the GPU backend when it initialises; on failure it falls
     back to the existing `softbuffer` path with a warning. The software
     rasteriser remains the CI/test backend (no display, no GPU).
   - Per-pixel alpha window shapes use the surface alpha where the platform
     supports it; where it does not (macOS Metal view alpha is the known
     risk), windows render as opaque rectangles and the limitation is
     recorded, not faked.
4. **Modern skin subset** — `wa-skin` parses `skin.xml` + `xml/*.xml`
   (roxmltree) into a static element tree: containers, images (BMP/PNG),
   colours, fonts, text labels. Scripts (`<Script>`, `.m` files) are detected
   and reported as unsupported with a warning; a skin whose root layout has
   no usable background image is reported unsupported instead of rendered
   incorrectly. Modern skins render as a backdrop: their background art
   draws behind the classic windows, which keep full interactivity. No
   script-driven behaviour is promised.
5. **Default skin** — `scripts/gen-skins.sh` (Python) authors the default skin
   as BMPs + `pledit.txt` + `viscolor.txt`, zipped into
   `fixtures/skins/default.wsz`, checked in. `ui` without `--skin` loads the
   embedded default skin; `--skin PATH` loads a user skin. A skin that fails
   to load falls back to the built-in palette skin and reports the defect.
6. **Skin switching without playback interruption** — skins parse on a worker
   thread; the result swaps atomically (`Arc<wa_skin::Skin>` into `UiApp`).
   A failed swap keeps the current skin and logs the defect.
7. **Security** — archive and image parsing is untrusted input: path
   traversal, zip bombs, malformed BMPs, and oversized entries are handled
   with explicit limits and tests. Fuzzing is M8; M5 ships the limits and
   unit tests for the known classes.

## Non-goals

- Maki VM or any script execution (ADR-0011). Modern skins are static only.
- Skin authoring/editing tools, skin download, skin search.
- Classic third-party plugin skins (`gen` plugins, `*.ini` plugin configs).
- Non-rectangular window shapes on platforms whose surface cannot do alpha
  (documented limitation, not faked).
- Changing the audio path or the player state machine. The `Canvas` trait
  gains two methods (`clear_transparent`, `apply_shape`) for window shapes;
  `blit` itself is unchanged.

## Approaches considered

### A. Classic only, software rasteriser (rejected)

`wa-skin` + sprite rendering on the existing software backend; `wgpu` and
modern skins deferred again. Smallest, fully CI-verifiable — but it repeats
the ADR-0014 deferral a second time and leaves the classic window-shape
masks (the most recognisable part of a classic skin) unrenderable, since
`softbuffer` windows are opaque rectangles.

### B. Classic + `wgpu`, no modern subset (rejected)

Builds the GPU backend and classic sprites; modern skins reported
unsupported. Safer than C, but the user chose the modern static subset too;
the Wasabi XML parser is a contained, testable unit, so deferring it buys
little.

### C. Classic + `wgpu` + modern static subset (chosen)

The full M5 as decided above. Larger milestone: three new subsystems
(`wa-skin`, `GpuCanvas`, modern subset). Accepted because each is separately
testable with synthetic fixtures, and the `Canvas` trait keeps window code
unchanged.

## How it will be built (parts the design fixes)

- **Crate layout:** new `crates/wa-skin` (archive, BMP, pedit/viscolor,
  atlas, classic layout table, modern XML subset). `wa-ui` depends on
  `wa-skin` for sprite rendering; `wa-app` gains `ui --skin`.
  `wa-skin` depends only on `wa-core` (errors) + third-party (`zip`,
  `png`, `roxmltree`).
- **Skin model:** `wa_skin::Skin` — an owned, immutable parsed skin:
  `ClassicSkin { sprites, pedit, viscolor, masks }` or
  `ModernSkin { elements, images }`, plus a `defects: Vec<SkinDefect>`
  report. Loading returns `Result<Skin, SkinError>`; a skin with defects
  but enough assets still loads (fallback per asset, not per skin).
- **Rendering:** window render functions take `&ActiveSkin`; when sprite
  assets for a window are present they blit, otherwise they draw the
  palette fallback. Sprite fonts replace `draw_text` calls for skin text;
  the built-in `font8x8` font remains for the palette skin. Modern skins
  draw their background art first, then classic widgets draw on top.
- **Atlas:** `wa-skin` packs decoded BMPs into one RGBA8 atlas with a
  rect-per-sprite map; `GpuCanvas` uploads it as a texture and draws quads
  with UVs. The software backend blits from the same atlas data.
- **Host:** `host.rs` gains a backend selection: try `wgpu` surface creation
  on window creation; on error, use `softbuffer` (existing code path).
  Presentation stays per-window; the render loop is unchanged apart from
  which `Canvas` implementation receives the draws.
- **Default skin generation:** `scripts/gen-skins.sh` writes BMPs with a
  small Python encoder (24-bit BMP, bottom-up), `pledit.txt`, `viscolor.txt`,
  and zips them (deflate) into `fixtures/skins/default.wsz`. The script is
  the source of truth for the fixture; CI regenerates and diffs, or the
  fixture is committed and the script is documented as its generator
  (decided in the plan; committed fixture is preferred for hermetic CI).
- **CLI:** `winamp-rs ui --skin PATH` (classic or modern, detected by
  contents: `skin.xml` present → modern, else classic). `ui --snapshot`
  renders with the loaded skin. `ui --null` unchanged.
- **Testing:** synthetic skins are built in tests by a test helper that
  writes BMPs + zips them in memory (no binary fixtures needed for unit
  tests). Reference-image tests cover sprite blits, sprite fonts, masks,
  and `pledit`/`viscolor` effects. The `wgpu` backend is unit-tested for
  atlas packing and quad batching; its on-screen behaviour is verified by
  manual run and recorded as such (CI has no GPU).

## Left to the builder

- Exact classic sprite offsets per window (extracted from upstream
  `draw_main.cpp`, `draw_eq.cpp`, `draw_pe.cpp`, `draw_vw.cpp`,
  `draw_sa.cpp` during implementation).
- The host keyboard shortcut for cycling skins (decided in the plan).
- `*.bmpskn` transparency key: which colour marks transparency in a shape
  mask. If the upstream tree does not settle it, use the community-standard
  magenta (`0xFF00FF`) and record the assumption in the code.
- Final modern element subset list (which WasabiXML element types to map;
  anything not listed is reported unsupported, never silently dropped).
- Whether `ui` embeds the default skin via `include_bytes!` or loads it
  from the fixture path at runtime (embedding is the safer default for a
  distributed binary).
- `wgpu` surface-alpha behaviour on macOS: verify at implementation time;
  if unsupported, record the limitation in ADR-0014's successor note and
  keep opaque rectangles there.
