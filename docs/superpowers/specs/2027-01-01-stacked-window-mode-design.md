# The stacked window mode

## Intent and the why

On Wayland the compositor owns the window geometry. `set_outer_position` does
nothing and no `Moved` event is ever sent, so the magnet, the grouped movement
and the remembered places have nothing to work with. The window can still be
dragged, because the app calls `Window::drag_window()` and winit turns that
into an `xdg_toplevel._move` request that the compositor carries out.

What is missing on Wayland is the *grouping*: the classic's windows can be
pulled together and then move as one. The stacked mode gives that back by
putting the four panels into **one** toplevel. The compositor moves that one
window, the panels move with it by construction, and the application never has
to position anything.

The user asked for it explicitly, with these requirements:

- one window holding all four panels,
- the mode chosen automatically on Wayland, and overridable,
- every panel folded to a 14-pixel bar on its own,
- every panel removable from the stack with its own close button, and
  bringable back from the main window's menu.

## Goals, non-goals, anti-goals

**Goals**

- One toplevel on Wayland holding the main window, the equalizer, the playlist
  and the spectrum analyzer.
- The panels move together because they are one surface.
- Each panel opens, closes and folds on its own; the stack follows.
- The separate-window mode keeps everything it has today, including the magnet
  and the remembered places.

**Non-goals**

- The magnet in stacked mode. There is one window; there is nothing to snap.
- A resizable playlist panel. The playlist keeps its 232-pixel height.
- The video window. Rustamp has none.
- A window outline that follows the skin's mask. The classic's docked window
  is a plain rectangle, and so is this one.

**Anti-goals**

- Inventing behaviour the classic does not have. The menu, the buttons and the
  folded bars are the classic's.
- A second set of panels. The stacked mode draws the same four panels, with
  the same hit tests and the same actions, that the separate mode draws in
  four windows.

## Constraints, and what the code says about them

- `#![deny(unsafe_code)]`, MSRV 1.89, edition 2024, strict clippy.
- User-visible strings through `StringId` and the `en`/`de` tables.
- `Host` keeps its three booleans; a mode is an enum, not a flag.
- The Wayland platform is decided the way winit decides it: `WAYLAND_DISPLAY`
  or `WAYLAND_SOCKET` is set and not empty. An empty variable counts as unset.
- **`request_inner_size` does not resize a Wayland window.** winit 0.30 never
  sends `xdg_toplevel.set_size`; it records the client's own size and the
  geometry hint, and the compositor's configure decides the real size. The
  size that the compositor *does* enforce is the min/max size hint, which
  winit sends as `xdg_toplevel.set_min_size` / `set_max_size`. The stacked
  window therefore **pins its size with both hints** and asks for the size as
  well: the hints make the compositor resize the window, the request sets the
  client's own size.

## Approaches

### A. One window, panels inside it (chosen)

One toplevel; each toplevel carries a list of panels. The separate mode is
then *one panel per window*, the stacked mode is *four panels in one window*,
and both share the drawing, the hit test and the actions.

**For:** one code path for both modes; the panels keep their own art and their
own behaviour; the compositor moves the stack.
**Against:** the host's per-window assumptions have to become per-panel.

### B. A second drawing path for the stacked mode

Keep the four windows and their code untouched; add a parallel path that draws
the four panels into one surface.

**For:** the separate mode cannot break.
**Against:** two drawing paths, two hit-test paths, two sets of bugs. The
panels' render functions would be called from two places.

### C. Keep four windows and make the compositor do the grouping

Not possible: `xdg_toplevel` has no relation that moves a group together, and
the app cannot position the windows in the first place.

## The parts of the how

### The mode

`--window-mode auto|single|separate`, a global option like `--backend`,
because `rustamp` without a subcommand opens the desktop. `auto` means
`single` on Wayland and `separate` everywhere else. The choice reaches the
host as `WindowMode`; `auto` is resolved when the host starts.

### The stack

The panels are stacked top to bottom in the classic's order: main,
equalizer, playlist, spectrum. The stack's width is the classic's 275 logical
pixels, times the layout scale and the display scale, like every other window.

Each panel has two states: **open** (in the stack) or not, and **folded** or
not. The main panel is always open; it cannot be taken out of the stack.

| panel | open | folded |
|---|---|---|
| main | 116 | 14 |
| equalizer | 116 | 14 |
| playlist | 232 | 14 |
| spectrum | 116 | 14 |

The heights are logical pixels. All four folded: 56 pixels, as asked.

### The canvas

The canvas grows a translation. The wrapper adds the panel's offset to every
rectangle and every text position, so a panel's render function is called
unchanged and draws itself at (0, 0) as it does today. Four of the trait's
methods are surface-wide and cannot be expressed as an offset, so the wrapper
gives them the panel's meaning:

- `clear` fills the **panel's** rectangle, not the whole surface. Each panel
  clears its own ground; the host clears the surface once before the panels
  are drawn.
- `size` is the **panel's** size, so the modern skin's backdrop is scaled to
  the panel and not to the whole stack.
- `clear_transparent` does nothing: the trait has no way to clear a rectangle
  to transparent, and nothing calls it.
- `apply_shape` does nothing: the window mask is the shape of a single
  window, and the stacked window is a rectangle.

### The pointer

The pointer arrives in the window's coordinates. The host finds the panel
whose rectangle holds the pointer, turns the position into panel-local
coordinates and runs that panel's own hit test. The result carries the
panel's kind, so the equalizer's close button closes the equalizer and the
playlist's close button closes the playlist. The kind travels with the target
in one new type, `PanelHit { kind, target }`.

A folded panel has its own 14-pixel bar, with its own hit test: the main
window has one today, the equalizer, the playlist and the spectrum need one
each.

### The actions

The same split applies to the actions: the panel's kind selects the action
function. The title bar's buttons are shared by all panels, so they are handled
per panel:

- the close button takes the panel out of the stack; the main panel's close
  button quits the application, as it does today,
- the shade button folds the panel, and a double click on a title bar folds
  the panel under the pointer,
- the minimize button takes the panel out of the stack; the main panel's
  minimize button minimizes the whole window, as it does today,
- a drag on any panel's title bar moves the whole window.

### The menu

The classic's own menu items do the work:

| menu item | stacked mode |
|---|---|
| *Main Window* | the main panel is always in the stack; the item shows it |
| *Playlist Editor* | takes the playlist panel out of or back into the stack |
| *Equalizer* | takes the equalizer panel out of or back into the stack |
| *Visualization → Start/Stop plug-in* | takes the spectrum panel out of or back into the stack |

The items are checkable and show whether their panel is in the stack, the way
the classic marks a window that is open. *Main Window* is disabled today and
has to be enabled, because the classic's item shows the main window.

### The window

One toplevel, its system title the application's own title, and no title bar
of its own: the main panel's title bar is the top of the stack.

Whenever a panel opens, closes or folds, the stack's height changes. The
application then sets the window's min and max inner size to the stack's size
— the compositor enforces those, which is the only size request that reaches
a Wayland compositor — and asks for the size as well. The window is not
resizable by the user, the way the classic's docked window is not.

The place of the stack is remembered in the configuration under the main
window's name, the way it is today. On Wayland the compositor owns it.

### The separate mode

Unchanged: four windows, the magnet, the groups, the remembered places, the
per-window fold on a double click and the per-window close. The nine places
of the host that read a window's kind or its folded state read the panel's
instead, and in the separate mode each window holds exactly one panel.

## What is left to the builder

1. The mode: the `WindowMode` enum, the command-line option, the platform
   test and the resolution of `auto`.
2. The panels: the panel state, the stack's layout and height, the canvas
   translation and the hit-test offset.
3. The host: one creation path for both modes, the drawing, the actions, the
   fold, the close and the minimize per panel, the stack's size.
4. The menu: the checkable window items and the enabled *Main Window*.
5. The folded bars of the equalizer, the playlist and the spectrum, with the
   panel's name on them, the way the classic draws a folded window.
6. The tests: the stack's layout and height, the hit test's offset, the mode's
   resolution, the folding, the closing and the menu's check marks.
7. The documentation: the ADR (`docs/architecture/adr/`), the project's status
   (`docs/project-status.md`) and the command-line manual
   (`docs/manual/cli.md`).
