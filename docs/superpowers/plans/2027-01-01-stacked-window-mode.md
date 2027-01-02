# The stacked window mode — implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Put the four windows into one toplevel on Wayland, so the compositor moves them together, with each panel opening, closing and folding on its own.

**Architecture:** One toplevel carries a list of panels. The separate mode is *one panel per window*, the stacked mode is *four panels in one window*, and both share the drawing, the hit test and the actions. A canvas wrapper translates the drawing into a panel's rectangle and gives the surface-wide canvas methods the panel's meaning.

**Tech Stack:** Rust 2024, MSRV 1.89, winit 0.30, wgpu 31, `#![deny(unsafe_code)]`.

**Spec:** `docs/superpowers/specs/2027-01-01-stacked-window-mode-design.md`

## Global Constraints

- `#![deny(unsafe_code)]`; edition 2024; MSRV 1.89; `cargo clippy --workspace --all-targets --locked -- -D warnings` must be clean (all + pedantic).
- User-visible strings go through `StringId` with the `en` and `de` tables in `crates/wa-ui/src/locales/`.
- `Host` keeps exactly three booleans. A mode is an enum, never a bool field.
- The Wayland platform is decided the way winit decides it: `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` set and not empty. An empty variable counts as unset.
- The window's size on Wayland is enforced by the min and max size hints (`xdg_toplevel.set_min_size` / `set_max_size`); `request_inner_size` alone does not reach the compositor.
- Build and test offline: `cargo build --offline`, `cargo test --offline`. The network may be unavailable.
- Commits go through the eval `commit` namespace, never `git add` / `git commit`.

## Review Focus

- A skin with no `pledit.bmp`: the playlist's frame must fall back to the palette and the title bar to the skin's `titlebar.bmp`, never to a blank band.
- A panel folded while the pointer is over another panel: the fold belongs to the panel under the pointer, not to the window.
- The stack's height after a panel closes or folds: the window's size hints and the drawing must agree, or the bottom of the stack is cut off.
- The pointer in the part of the window that the compositor has not resized yet: it must hit nothing rather than the wrong panel.
- The separate mode: the magnet, the groups and the remembered places must keep working exactly as before.

---

### Task 1: The mode, the platform rule and the command-line option

**Files:**
- Create: `crates/wa-ui/src/window_mode.rs`
- Modify: `crates/wa-ui/src/lib.rs` (export the module's items)
- Modify: `crates/wa-ui/src/host.rs` (`HostOptions.window_mode`, `Host` resolves `auto` at startup)
- Modify: `crates/wa-app/src/cli.rs` (the `--window-mode` option and `WindowChoice`)
- Modify: `crates/wa-app/src/commands.rs` (pass the mode into `HostOptions`)
- Test: `crates/wa-ui/tests/window_mode.rs` (create)
- Test: `crates/wa-app/tests/cli.rs` (modify)

**Interfaces:**
- Produces: `wa_ui::WindowMode { Auto, Single, Separate }` with `WindowMode::resolve(self, wayland: bool) -> WindowMode`; `wa_ui::wayland_session() -> bool`; `wa_ui::wayland_from_env(display: Option<&str>, socket: Option<&str>) -> bool`.
- Produces: `wa_ui::HostOptions { .., window_mode: WindowMode }`, defaulting to `WindowMode::Auto`.
- Produces: `wa_app::cli::WindowChoice { Auto, Single, Separate }` with `From<WindowChoice> for wa_ui::WindowMode`.

- [ ] **Step 1: Write the failing tests**

`crates/wa-ui/tests/window_mode.rs`:

```rust
use wa_ui::{WindowMode, wayland_from_env};

#[test]
fn auto_is_one_window_on_wayland() {
    assert_eq!(WindowMode::Auto.resolve(true), WindowMode::Single);
}

#[test]
fn auto_is_four_windows_elsewhere() {
    assert_eq!(WindowMode::Auto.resolve(false), WindowMode::Separate);
}

#[test]
fn an_explicit_mode_is_kept() {
    assert_eq!(WindowMode::Single.resolve(false), WindowMode::Single);
    assert_eq!(WindowMode::Separate.resolve(true), WindowMode::Separate);
}

#[test]
fn the_wayland_rule_follows_winit() {
    // An empty variable counts as unset, the way winit reads it.
    assert!(!wayland_from_env(Some(""), None));
    assert!(!wayland_from_env(None, Some("")));
    assert!(wayland_from_env(Some("wayland-0"), None));
    assert!(wayland_from_env(None, Some("7")));
    assert!(!wayland_from_env(None, None));
}
```

In `crates/wa-app/tests/cli.rs` add:

```rust
#[test]
fn the_window_mode_is_parsed() {
    let cli = Cli::try_parse_from(["rustamp", "--window-mode", "single"]).expect("parse");
    assert_eq!(cli.window_mode, Some(WindowChoice::Single));
}

#[test]
fn the_window_mode_defaults_to_auto() {
    let cli = Cli::try_parse_from(["rustamp"]).expect("parse");
    assert_eq!(cli.window_mode, None);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --offline -p wa-ui --test window_mode` — expected: FAIL, "unresolved import `wa_ui::WindowMode`".
Run: `cargo test --offline -p wa-app --test cli` — expected: FAIL, "no field `window_mode` on `Cli`".

- [ ] **Step 3: Implement the mode**

`crates/wa-ui/src/window_mode.rs`:

```rust
//! How the windows are put on the screen.

/// How the windows are put on the screen.
///
/// The stacked mode puts the four panels in one toplevel. On Wayland the
/// compositor owns the window geometry, so the application cannot move a
/// window or learn where it is: the panels have to travel together in one
/// window for the classic's grouping to survive there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowMode {
    /// One window on Wayland, four windows elsewhere.
    #[default]
    Auto,
    /// One window with the four panels in it.
    Single,
    /// Four windows, one per panel.
    Separate,
}

impl WindowMode {
    /// The mode that runs on a platform.
    #[must_use]
    pub fn resolve(self, wayland: bool) -> Self {
        match self {
            Self::Auto => {
                if wayland {
                    Self::Single
                } else {
                    Self::Separate
                }
            }
            Self::Single | Self::Separate => self,
        }
    }
}

/// Whether the application runs on a Wayland session.
///
/// The rule is winit's: `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` is set and not
/// empty. An empty variable counts as unset.
#[must_use]
pub fn wayland_session() -> bool {
    wayland_from_env(
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
        std::env::var("WAYLAND_SOCKET").ok().as_deref(),
    )
}

/// The Wayland rule, as a function of the two variables.
///
/// winit reads the variables this way, and the application has to pick the
/// same platform winit picks.
#[must_use]
pub fn wayland_from_env(display: Option<&str>, socket: Option<&str>) -> bool {
    display.is_some_and(|value| !value.is_empty()) || socket.is_some_and(|value| !value.is_empty())
}
```

Export it from `crates/wa-ui/src/lib.rs` with `pub use window_mode::{WindowMode, wayland_from_env, wayland_session};`.

In `crates/wa-ui/src/host.rs`: add `pub window_mode: WindowMode` to `HostOptions` (default `WindowMode::Auto`), store the resolved mode in `Host` (`mode: WindowMode`), and resolve it in `Host::new` with `options.window_mode.resolve(wayland_session())`.

In `crates/wa-app/src/cli.rs`: add the global option

```rust
    /// How the windows are put on the screen.
    ///
    /// `auto` puts the four panels in one window on Wayland and in four
    /// windows elsewhere, `single` always uses one window and `separate`
    /// always uses four.
    #[arg(long, global = true, value_name = "MODE")]
    pub window_mode: Option<WindowChoice>,
```

with

```rust
/// How the windows are put on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum WindowChoice {
    /// One window on Wayland, four windows elsewhere.
    Auto,
    /// One window with the four panels in it.
    Single,
    /// Four windows, one per panel.
    Separate,
}

impl From<WindowChoice> for wa_ui::WindowMode {
    fn from(choice: WindowChoice) -> Self {
        match choice {
            WindowChoice::Auto => Self::Auto,
            WindowChoice::Single => Self::Single,
            WindowChoice::Separate => Self::Separate,
        }
    }
}
```

In `crates/wa-app/src/commands.rs`: read the choice into the `HostOptions`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test window_mode && cargo test --offline -p wa-app --test cli` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Add the window mode and the Wayland rule".

---

### Task 2: The canvas that draws in a panel's rectangle

**Files:**
- Modify: `crates/wa-ui/src/canvas.rs` (the `OffsetCanvas` wrapper)
- Modify: `crates/wa-ui/src/lib.rs` (export `OffsetCanvas`)
- Test: `crates/wa-ui/tests/canvas.rs` (modify)

**Interfaces:**
- Produces: `wa_ui::OffsetCanvas<'a, C>` with `OffsetCanvas::new(canvas: &'a mut C, origin: (i32, i32), region: Rect) -> Self`, implementing `Canvas`.

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/canvas.rs` add:

```rust
#[test]
fn a_rect_is_drawn_at_the_offset() {
    let mut canvas = SoftwareCanvas::new(20, 20);
    {
        let mut offset = OffsetCanvas::new(&mut canvas, (5, 7), Rect::new(0, 0, 10, 10));
        offset.fill_rect(Rect::new(0, 0, 3, 3), Color::rgb(1, 2, 3));
    }
    assert_eq!(canvas.pixel(5, 7), Some(Color::rgb(1, 2, 3)));
    assert_eq!(canvas.pixel(7, 9), Some(Color::rgb(1, 2, 3)));
    assert_eq!(canvas.pixel(4, 7), None);
}

#[test]
fn clearing_fills_only_the_panel() {
    let mut canvas = SoftwareCanvas::new(20, 20);
    {
        let mut offset = OffsetCanvas::new(&mut canvas, (5, 0), Rect::new(0, 0, 10, 10));
        offset.clear(Color::rgb(9, 9, 9));
    }
    assert_eq!(canvas.pixel(5, 0), Some(Color::rgb(9, 9, 9)));
    assert_eq!(canvas.pixel(14, 9), Some(Color::rgb(9, 9, 9)));
    assert_eq!(canvas.pixel(15, 0), None);
    assert_eq!(canvas.pixel(0, 0), None);
}

#[test]
fn the_size_is_the_panels_size() {
    let mut canvas = SoftwareCanvas::new(20, 20);
    let offset = OffsetCanvas::new(&mut canvas, (0, 0), Rect::new(0, 0, 275, 116));
    assert_eq!(offset.size(), (275, 116));
}

#[test]
fn the_shape_is_not_applied() {
    // The stacked window is a rectangle: a window's mask is the shape of a
    // single window and must not cut the panels out of the stack.
    let mut canvas = SoftwareCanvas::new(20, 20);
    {
        let mut offset = OffsetCanvas::new(&mut canvas, (0, 0), Rect::new(0, 0, 20, 20));
        offset.apply_shape(&Shape::Ellipse);
    }
    assert_eq!(canvas.pixel(0, 0), Some(Color::rgba(0, 0, 0, 255)));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --offline -p wa-ui --test canvas` — expected: FAIL, "unresolved import `wa_ui::OffsetCanvas`".

- [ ] **Step 3: Implement the wrapper**

In `crates/wa-ui/src/canvas.rs`:

```rust
/// A canvas that draws inside a rectangle of another canvas.
///
/// The wrapper gives the surface-wide methods of the [`Canvas`] trait the
/// panel's meaning: `clear` fills the panel's own rectangle, `size` is the
/// panel's size, and the shape and the transparent clear do nothing, because
/// a window's mask is the shape of a single window and the stack is a plain
/// rectangle.
pub struct OffsetCanvas<'a, C> {
    /// The canvas underneath.
    canvas: &'a mut C,
    /// Where the panel's own (0, 0) sits.
    origin: (i32, i32),
    /// The panel's rectangle, in the canvas's own pixels.
    region: Rect,
}

impl<'a, C: Canvas> OffsetCanvas<'a, C> {
    /// Draws into `canvas`, with the panel's (0, 0) at `origin`.
    #[must_use]
    pub fn new(canvas: &'a mut C, origin: (i32, i32), region: Rect) -> Self {
        Self { canvas, origin, region }
    }

    /// The panel's rectangle, moved to where it sits.
    fn shift(&self, rect: Rect) -> Rect {
        Rect::new(rect.x + self.origin.0, rect.y + self.origin.1, rect.width, rect.height)
    }
}

impl<C: Canvas> Canvas for OffsetCanvas<'_, C> {
    fn size(&self) -> (u32, u32) {
        (u32::try_from(self.region.width).unwrap_or(0), u32::try_from(self.region.height).unwrap_or(0))
    }

    fn clear(&mut self, color: Color) {
        self.canvas.fill_rect(self.region, color);
    }

    fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.canvas.fill_rect(self.shift(rect), color);
    }

    fn blend_rect(&mut self, rect: Rect, color: Color) {
        self.canvas.blend_rect(self.shift(rect), color);
    }

    fn blit(&mut self, source: &Sprite, dest: Rect) {
        self.canvas.blit(source, self.shift(dest));
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32) {
        self.canvas.draw_text(x + self.origin.0, y + self.origin.1, text, color, scale);
    }

    fn clear_transparent(&mut self) {}

    fn apply_shape(&mut self, _shape: &Shape) {}
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test canvas` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Draw in a panel's rectangle".

---

### Task 3: The panels and the stack's layout

**Files:**
- Modify: `crates/wa-ui/src/host.rs` (the `Panel`, `PanelSlot` and `StackLayout` types and `stack_layout`)
- Modify: `crates/wa-ui/src/lib.rs` (export them)
- Test: `crates/wa-ui/tests/host_logic.rs` (modify)

**Interfaces:**
- Produces: `wa_ui::Panel { kind: WindowKind, open: bool, shaded: bool }` with `Panel::new(kind) -> Panel` (open, not shaded).
- Produces: `wa_ui::PanelSlot { kind: WindowKind, rect: Rect, shaded: bool }`.
- Produces: `wa_ui::StackLayout { slots: Vec<PanelSlot>, size: (u32, u32) }`.
- Produces: `wa_ui::stack_layout(panels: &[Panel]) -> StackLayout` (logical pixels; the closed panels are left out; a folded panel is 14 pixels tall).

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/host_logic.rs` add:

```rust
#[test]
fn the_stack_is_as_tall_as_its_panels() {
    let panels = [
        Panel::new(WindowKind::Main),
        Panel::new(WindowKind::Equalizer),
        Panel::new(WindowKind::Playlist),
        Panel::new(WindowKind::Visualization),
    ];
    let layout = stack_layout(&panels);
    assert_eq!(layout.size, (275, 116 + 116 + 232 + 116));
    assert_eq!(layout.slots.len(), 4);
    assert_eq!(layout.slots[0].rect, Rect::new(0, 0, 275, 116));
    assert_eq!(layout.slots[1].rect, Rect::new(0, 116, 275, 116));
    assert_eq!(layout.slots[2].rect, Rect::new(0, 232, 275, 232));
    assert_eq!(layout.slots[3].rect, Rect::new(0, 464, 275, 116));
}

#[test]
fn a_folded_panel_is_fourteen_pixels_tall() {
    let panels = [Panel::new(WindowKind::Main), Panel {
        kind: WindowKind::Equalizer,
        open: true,
        shaded: true,
    }];
    let layout = stack_layout(&panels);
    assert_eq!(layout.slots[1].rect.height, 14);
    assert_eq!(layout.size.1, 116 + 14);
}

#[test]
fn all_four_folded_are_fifty_six_pixels_tall() {
    let panels = [
        Panel { kind: WindowKind::Main, open: true, shaded: true },
        Panel { kind: WindowKind::Equalizer, open: true, shaded: true },
        Panel { kind: WindowKind::Playlist, open: true, shaded: true },
        Panel { kind: WindowKind::Visualization, open: true, shaded: true },
    ];
    assert_eq!(stack_layout(&panels).size, (275, 56));
}

#[test]
fn a_closed_panel_is_not_in_the_stack() {
    let panels = [
        Panel::new(WindowKind::Main),
        Panel { kind: WindowKind::Equalizer, open: false, shaded: false },
        Panel::new(WindowKind::Playlist),
    ];
    let layout = stack_layout(&panels);
    assert_eq!(layout.slots.len(), 2);
    assert_eq!(layout.slots[1].kind, WindowKind::Playlist);
    assert_eq!(layout.slots[1].rect.y, 116);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: FAIL, "unresolved import `wa_ui::Panel`".

- [ ] **Step 3: Implement the layout**

In `crates/wa-ui/src/host.rs`:

```rust
/// The height of a folded panel's bar.
const PANEL_SHADE_HEIGHT: i32 = 14;

/// One of the panels of a window.
///
/// The stacked mode holds all four panels in one window; the separate mode
/// holds one panel in each of the four windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panel {
    /// Which panel this is.
    pub kind: WindowKind,
    /// Whether the panel is in the window.
    pub open: bool,
    /// Whether the panel is folded to its bar.
    pub shaded: bool,
}

impl Panel {
    /// A panel that is in the window and unfolded.
    #[must_use]
    pub fn new(kind: WindowKind) -> Self {
        Self { kind, open: true, shaded: false }
    }
}

/// A panel's place in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelSlot {
    /// Which panel this is.
    pub kind: WindowKind,
    /// Where the panel sits, in logical pixels.
    pub rect: Rect,
    /// Whether the panel is folded to its bar.
    pub shaded: bool,
}

/// The layout of a window's panels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackLayout {
    /// The panels, top to bottom.
    pub slots: Vec<PanelSlot>,
    /// The window's size, in logical pixels.
    pub size: (u32, u32),
}

/// Lays the panels out in a window, top to bottom.
///
/// The closed panels are left out; a folded panel is [`PANEL_SHADE_HEIGHT`]
/// pixels tall. The width is the classic's 275 pixels.
#[must_use]
pub fn stack_layout(panels: &[Panel]) -> StackLayout {
    let mut slots = Vec::new();
    let mut y = 0;
    for panel in panels.iter().filter(|panel| panel.open) {
        let height = if panel.shaded {
            PANEL_SHADE_HEIGHT
        } else {
            i32::try_from(panel.kind.logical_size().1).unwrap_or(0)
        };
        slots.push(PanelSlot {
            kind: panel.kind,
            rect: Rect::new(0, y, 275, height),
            shaded: panel.shaded,
        });
        y += height;
    }
    StackLayout {
        slots,
        size: (275, u32::try_from(y).unwrap_or(0)),
    }
}
```

`WindowKind::logical_size()` must exist: it returns the panel's size in logical pixels — `Main` and `Visualization` (275, 116), `Equalizer` (275, 116), `Playlist` (275, 232). If the host does not have it yet, add it to `crates/wa-ui/src/model.rs`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Lay the panels out in one window".

---

### Task 4: The stack is drawn in one window

**Files:**
- Modify: `crates/wa-ui/src/host.rs` (the window creation, the drawing, the surface)
- Modify: `crates/wa-ui/src/snapshot.rs` (the stacked snapshot)
- Test: `crates/wa-ui/tests/snapshots.rs` (modify)
- Test: `crates/wa-ui/tests/host_logic.rs` (modify)

**Interfaces:**
- Consumes: `Panel`, `PanelSlot`, `StackLayout`, `stack_layout`, `OffsetCanvas` (Tasks 2 and 3).
- Produces: `wa_ui::render_panel(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin, scale: u32, kind: WindowKind, shaded: bool, active: bool)` — draws one panel at (0, 0); the host translates it.

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/snapshots.rs` add a test that renders the stacked window with the built-in skin and checks that the panels are one under the other:

```rust
#[test]
fn the_stacked_window_holds_the_four_panels() {
    let layout = stack_layout(&[
        Panel::new(WindowKind::Main),
        Panel::new(WindowKind::Equalizer),
        Panel::new(WindowKind::Playlist),
        Panel::new(WindowKind::Visualization),
    ]);
    assert_eq!(layout.size, (275, 116 + 116 + 232 + 116));

    let mut canvas = SoftwareCanvas::new(layout.size.0, layout.size.1);
    let palette = Skin::builtin();
    // The main panel's title bar is the top of the stack, and the
    // spectrum's own ground is at the bottom of it.
    render_panel(&mut canvas, &model(), &ActiveSkin::builtin(), 1, WindowKind::Main, false, true, None);
    assert_eq!(canvas.pixel(10, 5), Some(palette.title_text));
    render_panel(&mut canvas, &model(), &ActiveSkin::builtin(), 1, WindowKind::Visualization, false, true, None);
    assert_ne!(canvas.pixel(10, 470), Some(palette.title_text));
}
```

(The colour of the title bar's text is the palette's `title_text`.)

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test --offline -p wa-ui --test snapshots` — expected: FAIL, "unresolved import `wa_ui::render_panel`".

- [ ] **Step 3: Implement the drawing**

In `crates/wa-ui/src/host.rs`, split the current per-kind drawing into a free function:

```rust
/// Draws one panel at (0, 0) of `canvas`.
///
/// The stacked mode draws every panel into one surface and moves the panel
/// with the canvas; the separate mode draws the one panel of its window.
pub fn render_panel(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
    kind: WindowKind,
    shaded: bool,
    active: bool,
) {
    match kind {
        WindowKind::Main => {
            if shaded {
                render_main_shaded(canvas, model, skin, scale, active, None);
            } else {
                render_main(canvas, model, skin, scale, active, false, None);
            }
        }
        WindowKind::Equalizer => render_equalizer(canvas, model, skin, scale, shaded),
        WindowKind::Playlist => render_playlist(canvas, model, skin, scale, shaded),
        WindowKind::Visualization => {
            let vis = ...;
            render_visualization(canvas, model, skin, scale, vis.as_ref(), shaded);
        }
    }
}
```

The visualisation needs the plugin's picture, which the host has; give `render_panel` the picture as `Option<&Sprite>`:

```rust
pub fn render_panel(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
    kind: WindowKind,
    shaded: bool,
    active: bool,
    vis: Option<&Sprite>,
)
```

(the host's `draw_window` then calls it once per panel, with the canvas wrapped in `OffsetCanvas` for the stacked mode)

In the host's `draw_window`: for the stacked mode, clear the surface once, then for every open panel wrap the canvas in `OffsetCanvas` (with the panel's offset and its rectangle) and in `ScaledCanvas` (the scale), and call `render_panel`.

The snapshot in `crates/wa-ui/src/snapshot.rs` draws the stack the same way: one canvas of the stack's size, every panel drawn at its offset.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui` — expected: PASS, and the reference image `crates/wa-ui/tests/reference/windows.png` must be regenerated (delete it, run the test twice, and commit the new image).

- [ ] **Step 5: Commit**

Subject: "Draw the panels in one window".

---

### Task 5: The pointer finds the panel under it

**Files:**
- Modify: `crates/wa-ui/src/model.rs` (the `PanelHit` type)
- Modify: `crates/wa-ui/src/host.rs` (the hit test and the action dispatch)
- Modify: `crates/wa-ui/src/lib.rs` (export `PanelHit`)
- Test: `crates/wa-ui/tests/host_logic.rs` (modify)

**Interfaces:**
- Produces: `wa_ui::PanelHit { kind: WindowKind, target: HitTarget }`.
- Produces: `wa_ui::panel_at(slots: &[PanelSlot], x: i32, y: i32) -> Option<(WindowKind, i32, i32)>` — the panel under `(x, y)` and the position inside it.

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/host_logic.rs` add:

```rust
#[test]
fn the_pointer_finds_the_panel_under_it() {
    let layout = stack_layout(&[
        Panel::new(WindowKind::Main),
        Panel::new(WindowKind::Equalizer),
        Panel::new(WindowKind::Playlist),
    ]);
    let (kind, x, y) = panel_at(&layout.slots, 10, 120).expect("a panel");
    assert_eq!(kind, WindowKind::Equalizer);
    assert_eq!((x, y), (10, 4));
}

#[test]
fn the_pointer_below_the_stack_hits_nothing() {
    let layout = stack_layout(&[Panel::new(WindowKind::Main)]);
    assert!(panel_at(&layout.slots, 10, 200).is_none());
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: FAIL, "unresolved import `wa_ui::panel_at`".

- [ ] **Step 3: Implement the lookup**

In `crates/wa-ui/src/host.rs`:

```rust
/// The panel under `(x, y)`, and the position inside it.
///
/// The position is the pointer's own, measured from the panel's top left
/// corner, so the panel's hit test can be run unchanged.
#[must_use]
pub fn panel_at(slots: &[PanelSlot], x: i32, y: i32) -> Option<(WindowKind, i32, i32)> {
    for slot in slots {
        if slot.rect.contains(x, y) {
            return Some((slot.kind, x - slot.rect.x, y - slot.rect.y));
        }
    }
    None
}
```

The host's `hit_test` returns `Option<PanelHit>`: it finds the window, takes its `StackLayout`, calls `panel_at`, and runs that panel's hit test with the local position. The separate mode has one slot per window, so the same code serves it.

The host's `action_for_target` takes the `PanelHit` and dispatches on `hit.kind`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Find the panel under the pointer".

---

### Task 6: The panels fold, close and come back

**Files:**
- Modify: `crates/wa-ui/src/host.rs` (the title bar's buttons per panel, the fold, the close, the minimize)
- Test: `crates/wa-ui/tests/host_logic.rs` (modify)

**Interfaces:**
- Produces: `wa_ui::toggle_panel(panels: &mut [Panel], kind: WindowKind) -> bool` — opens a closed panel, closes an open one; returns whether the panel is now open.
- Produces: `wa_ui::fold_panel(panels: &mut [Panel], kind: WindowKind) -> bool` — folds an unfolded panel, unfolds a folded one; returns whether the panel is now folded.

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/host_logic.rs` add:

```rust
#[test]
fn folding_a_panel_makes_the_stack_shorter() {
    let mut panels = [Panel::new(WindowKind::Main), Panel::new(WindowKind::Equalizer)];
    assert!(fold_panel(&mut panels, WindowKind::Equalizer));
    assert_eq!(stack_layout(&panels).size.1, 116 + 14);
    assert!(!fold_panel(&mut panels, WindowKind::Equalizer));
    assert_eq!(stack_layout(&panels).size.1, 116 + 116);
}

#[test]
fn closing_a_panel_takes_it_out_of_the_stack() {
    let mut panels = [Panel::new(WindowKind::Main), Panel::new(WindowKind::Equalizer)];
    assert!(!toggle_panel(&mut panels, WindowKind::Equalizer));
    assert_eq!(stack_layout(&panels).slots.len(), 1);
    assert!(toggle_panel(&mut panels, WindowKind::Equalizer));
    assert_eq!(stack_layout(&panels).slots.len(), 2);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: FAIL, "unresolved import `wa_ui::fold_panel`".

- [ ] **Step 3: Implement the toggles**

In `crates/wa-ui/src/host.rs`:

```rust
/// Opens a closed panel, or closes an open one.
///
/// Returns whether the panel is open afterwards.
pub fn toggle_panel(panels: &mut [Panel], kind: WindowKind) -> bool {
    let Some(panel) = panels.iter_mut().find(|panel| panel.kind == kind) else {
        return false;
    };
    panel.open = !panel.open;
    panel.open
}

/// Folds an unfolded panel, or unfolds a folded one.
///
/// Returns whether the panel is folded afterwards.
pub fn fold_panel(panels: &mut [Panel], kind: WindowKind) -> bool {
    let Some(panel) = panels.iter_mut().find(|panel| panel.kind == kind) else {
        return false;
    };
    panel.shaded = !panel.shaded;
    panel.shaded
}
```

In the host: the title bar's close button folds... no: the close button *closes* the panel under the pointer (`toggle_panel`), except the main panel, whose close button quits the application, as it does today. The shade button folds the panel under the pointer. The minimize button takes the panel out of the stack, except the main panel's, which minimizes the whole window. A double click on a title bar folds the panel under the pointer.

After every change the host recomputes the stack's layout and asks the window for its new size (Task 9).

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Fold and close the panels".

---

### Task 7: The folded bar of the equalizer, the playlist and the spectrum

**Files:**
- Modify: `crates/wa-ui/src/windows/equalizer.rs` (the folded bar)
- Modify: `crates/wa-ui/src/windows/playlist.rs` (the folded bar)
- Modify: `crates/wa-ui/src/windows/visualization.rs` (the folded bar)
- Test: `crates/wa-ui/tests/windows.rs` (modify)

**Interfaces:**
- Produces: in each of the three modules, `pub fn <panel>_shade_layout() -> ShadeLayout` (the bar's title bar and its buttons), `pub fn <panel>_shade_hit_test(x: i32, y: i32) -> Option<HitTarget>`, and the drawing inside the existing `render_<panel>` when `shaded` is true.

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/windows.rs` add:

```rust
#[test]
fn a_folded_panel_is_a_bar_of_fourteen_pixels() {
    assert_eq!(equalizer_shade_layout().title_bar.height, 14);
    assert_eq!(playlist_shade_layout().title_bar.height, 14);
    assert_eq!(visualization_shade_layout().title_bar.height, 14);
}

#[test]
fn a_folded_panel_has_its_own_buttons() {
    assert_eq!(equalizer_shade_hit_test(264, 3), Some(HitTarget::ShadeButton));
    assert_eq!(playlist_shade_hit_test(264, 3), Some(HitTarget::CloseButton));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --offline -p wa-ui --test windows` — expected: FAIL, "unresolved import `wa_ui::equalizer_shade_layout`".

- [ ] **Step 3: Implement the folded bars**

The main window's folded bar is the model: `shade_layout()` in `crates/wa-ui/src/windows/main.rs` has a title bar of 275×14, a clock, an analyser, the mini transport buttons, the position bar and the shade and close buttons at the right.

For the three other panels the bar is simpler: the title bar of 275×14, the panel's name drawn on it with the skin's title bar strip (`skin.title_bar_strip(active, true)`), and the shade and close buttons at the right (the same places as the main window's bar: the shade button at (254, 3, 9, 9) and the close button at (264, 3, 9, 9)).

Each module gets:

```rust
/// The height of a folded panel's bar.
pub fn equalizer_shade_layout() -> ShadeLayout { ... }

/// The part of the folded bar at `(x, y)`, in logical pixels.
#[must_use]
pub fn equalizer_shade_hit_test(x: i32, y: i32) -> Option<HitTarget> { ... }
```

and the `render_equalizer` (and the other two) draw the bar instead of the window when `shaded` is true.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test windows` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Give the other panels a folded bar".

---

### Task 8: The menu opens and closes the panels, and says which are open

**Files:**
- Modify: `crates/wa-ui/src/menu.rs` (the `MenuContext`, the checkable items, the enabled *Main Window*)
- Modify: `crates/wa-ui/src/host.rs` (the menu context, the commands)
- Test: `crates/wa-ui/tests/menu.rs` (modify)

**Interfaces:**
- Produces: `wa_ui::MenuContext { .., open_panels: [bool; 4] }` — indexed by the window kind's order (main, equalizer, playlist, visualisation).
- Produces: `wa_ui::MenuCommand::ShowWindow(WindowKind)` as a `HostCommand` (the *Main Window* item shows the main window; it never hides it).

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/menu.rs` add:

```rust
#[test]
fn the_window_items_are_ticked_when_their_panel_is_open() {
    let mut context = context();
    context.open_panels = [true, false, true, false];
    assert_eq!(MenuCommand::MainWindow.state(&context), MenuState::Checked);
    assert_eq!(MenuCommand::Equalizer.state(&context), MenuState::Enabled);
    assert_eq!(MenuCommand::PlaylistEditor.state(&context), MenuState::Checked);
}

#[test]
fn the_main_window_item_is_not_disabled() {
    assert_ne!(MenuCommand::MainWindow.state(&context()), MenuState::Disabled);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --offline -p wa-ui --test menu` — expected: FAIL, "no field `open_panels` on `MenuContext`".

- [ ] **Step 3: Implement the checkable items**

In `crates/wa-ui/src/menu.rs`: add the field to `MenuContext`, fill it in `MenuCommand::state`:

```rust
            Self::MainWindow => context.open_panels[0],
            Self::Equalizer => context.open_panels[1],
            Self::PlaylistEditor => context.open_panels[2],
            Self::StartStopPlugIn => context.open_panels[3],
```

and remove `MainWindow` from the unsupported list so the item is drawn enabled.

In `host_action`, add

```rust
        MenuCommand::MainWindow => HostCommand::ShowWindow(WindowKind::Main),
```

In the host, `HostCommand::ShowWindow(kind)` opens the panel (and shows the window in the separate mode), and `HostCommand::ToggleWindow(kind)` toggles the panel. The host's `menu_context` fills `open_panels` from the panels.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test menu` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Open the panels from the menu".

---

### Task 9: The window follows the stack's size

**Files:**
- Modify: `crates/wa-ui/src/host.rs` (the size request, the size hints)
- Test: `crates/wa-ui/tests/host_logic.rs` (modify)

**Interfaces:**
- Consumes: `stack_layout` (Task 3).
- Produces: `wa_ui::stack_size(panels: &[Panel]) -> (u32, u32)` — the logical size of the stack.

- [ ] **Step 1: Write the failing test**

In `crates/wa-ui/tests/host_logic.rs` add:

```rust
#[test]
fn the_window_is_as_big_as_the_stack() {
    let mut panels = [Panel::new(WindowKind::Main), Panel::new(WindowKind::Playlist)];
    assert_eq!(stack_size(&panels), (275, 116 + 232));
    assert!(toggle_panel(&mut panels, WindowKind::Playlist));
    assert_eq!(stack_size(&panels), (275, 116));
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: FAIL, "unresolved import `wa_ui::stack_size`".

- [ ] **Step 3: Implement the size request**

In `crates/wa-ui/src/host.rs`:

```rust
/// The size of the stack of panels, in logical pixels.
#[must_use]
pub fn stack_size(panels: &[Panel]) -> (u32, u32) {
    stack_layout(panels).size
}
```

In the host, after every change to the panels, the stacked window is given the stack's size in physical pixels:

```rust
    /// Gives the stacked window the size of the stack.
    ///
    /// The size hints are what a Wayland compositor enforces: winit never
    /// sends `xdg_toplevel.set_size`, so the request alone would not resize
    /// the window. The hints pin the window to the stack, and the request
    /// sets the client's own size.
    fn resize_stacked_window(&mut self, index: usize) {
        let (width, height) = stack_size(&self.windows[index].panels);
        let scale = self.logical_scale();
        let physical = winit::dpi::PhysicalSize::new(
            u32::try_from(width.saturating_mul(scale)).unwrap_or(1),
            u32::try_from(height.saturating_mul(scale)).unwrap_or(1),
        );
        let window = &self.windows[index].window;
        window.set_min_inner_size(Some(winit::dpi::PhysicalSize::new(physical.width, physical.height)));
        window.set_max_inner_size(Some(physical));
        let _ = window.request_inner_size(physical);
    }
```

(the display's scale factor is applied on top, where the host already scales the other windows' sizes)

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui --test host_logic` — expected: PASS.

- [ ] **Step 5: Commit**

Subject: "Keep the window as big as the stack".

---

### Task 10: The separate mode keeps working

**Files:**
- Modify: `crates/wa-ui/src/host.rs` (the separate mode's windows, the magnet, the groups, the places)
- Test: `crates/wa-ui/tests/host_logic.rs` (modify)
- Test: `crates/wa-ui/tests/snapshots.rs` (modify)

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Write the failing test**

In `crates/wa-ui/tests/host_logic.rs` add a test that the magnet and the groups still work with the panel model in place — the existing tests `snapping_moves_both_axes`, `the_windows_of_the_group_move_with_the_dragged_one` and `snapping_names_the_window_it_snapped_to` must keep passing unchanged, and one new test:

```rust
#[test]
fn the_separate_mode_has_one_panel_per_window() {
    // The four windows of the separate mode hold one panel each, so the
    // panel's kind is the window's kind.
    let panels = [Panel::new(WindowKind::Main)];
    assert_eq!(panels[0].kind, WindowKind::Main);
}
```

- [ ] **Step 2: Run the tests**

Run: `cargo test --offline -p wa-ui` — expected: PASS after the host is changed to the panel model.

- [ ] **Step 3: Make the separate mode hold one panel per window**

The host creates four windows in the separate mode, each with one panel, and one window in the stacked mode, with the four panels. The magnet, the groups and the remembered places keep their behaviour in the separate mode; in the stacked mode there is one window, so the magnet does nothing and the place is remembered under the main window's name.

The reference image `crates/wa-ui/tests/reference/windows.png` shows the separate mode's four windows and must not change.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --offline -p wa-ui` — expected: PASS, and `crates/wa-ui/tests/reference/windows.png` must be unchanged (the separate mode looks the same).

- [ ] **Step 5: Commit**

Subject: "Keep the separate mode as it was".

---

### Task 11: The documentation

**Files:**
- Create: `docs/architecture/adr/0018-stacked-window-mode.md`
- Modify: `docs/project-status.md`
- Modify: `docs/manual/cli.md`

- [ ] **Step 1: Write the ADR**

The ADR records: the context (the compositor owns the geometry on Wayland), the decision (one toplevel with the four panels, chosen automatically on Wayland), the alternatives (four windows and the compositor's grouping; a second drawing path), and the consequences (the magnet does nothing in the stacked mode; the window's size follows the stack through the size hints).

- [ ] **Step 2: Update the project's status**

Add the entry to `docs/project-status.md` under the completed work, with the date.

- [ ] **Step 3: Update the command-line manual**

In `docs/manual/cli.md` document `--window-mode` with its three values, next to `--backend`.

- [ ] **Step 4: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --offline --locked -- -D warnings && cargo test --workspace --offline --locked && cargo build --workspace --offline --locked` — expected: clean, and every test passing.

- [ ] **Step 5: Commit**

Subject: "Write the stacked window mode up".
