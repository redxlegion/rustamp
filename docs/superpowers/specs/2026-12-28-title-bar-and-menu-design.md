# Main window title bar and menu — design

## Intent

The main window is missing the chrome every Winamp has: a menu button at the top left of the
title bar and the minimize / shade / close buttons at the top right. The menu has to be the
original's menu, not an invented one, and the buttons have to sit where the original puts them
and use the original's art.

The original is the reference: `../winamp/Src/Winamp/` (read-only, never modified).

## Goals

- A menu button at the classic position in the title bar's top-left corner that opens the
  original's main menu, ported leaf by leaf from `Winamp.rc`.
- Minimize, shade and close buttons at the classic positions in the title bar's top-right
  corner, with the classic's art, hit areas and behaviour.
- The menu is a real popup window, like the original's `DoTrackPopup`, not an overlay inside
  the main window.
- The full original menu tree is present. Leaves that rustamp cannot perform yet are drawn
  disabled — the original's own idiom for unavailable items (`Winamp.rc:1323` renders
  "(no bookmarks)" with the `INACTIVE` flag).
- The accelerators the menu shows are live key bindings, as in the original.
- The shade button opens the classic's windowshade bar, with its clock, analyser, mini
  transport buttons and mini position slider.

## Non-goals

- No new player features. The menu exposes what rustamp already does; it does not add URL
  streaming, bookmarks, a preferences window, video, a jump-to-time dialog or a help window.
- No tray icon. "Main Window" therefore cannot hide the main window (there would be no way
  back), so it is disabled.
- No port of the classic clutterbar (the vertical five-button strip on the left of the main
  window) and no port of the classic "app icon" Easter egg.

## Anti-goals

- A menu that looks like a modern application menu. The menu is drawn by rustamp in the
  classic's dark palette, but it is a menu, not a styled widget soup.
- Menu entries that silently do nothing. Every enabled leaf performs its action; every leaf
  rustamp cannot perform is disabled and visibly so.
- Accelerator hints that do nothing. A hint is shown only for a binding that exists.

## Constraints

- `#![forbid(unsafe_code)]` except in the `wa-ui` host module and `wa-plugin-host`.
- MSRV 1.89, edition 2024, clippy `all` + `pedantic` clean.
- The windows are undecorated (`host.rs:462`), so the title bar is the only chrome rustamp
  draws itself.
- Every user-visible string goes through `StringId` and the `en`/`de` locale tables.
- Classic skins are `.wsz` archives. The classic 2.91 base skin's `titlebar.bmp` is 344×87
  (`fixtures/skins/default.wsz` is the Winamp 5 default skin and has a plain 275×14 bar
  instead), so the art lookup has to handle both.
- winit 0.30 has no `Window::set_focus`; the only focus lever is
  `WindowAttributes::with_active(true)` at creation.

## What the original does

All references are to `../winamp/Src/Winamp/`.

### The title bar buttons

`Ui.cpp:577` `do_titlebuttons` gives the hit areas and the behaviour; `draw_main.cpp:15`
`draw_tbuttons` gives the art. `inreg` (`Ui.cpp:16`) is inclusive on both ends.

| button | hit area (logical px) | art in `titlebar.bmp` | pressed art | behaviour |
|---|---|---|---|---|
| app icon | 6,3 – 14,12 | (0,0) 9×9 → dest (6,3) | (0,9) | the classic's app-icon button; rustamp uses it as the menu button |
| minimize | 244,3 – 253,12 | (9,0) 9×9 → dest (244,3) | (9,9) | `ShowWindow(SW_MINIMIZE)` |
| shade | 254,3 – 262,12 | (0,18) 9×9 → dest (254,3) | (9,18) | toggle windowshade (`WINAMP_OPTIONS_WINDOWSHADE`) |
| close | 264,3 – 272,12 | (18,0) 9×9 → dest (264,3) | (18,9) | quit (`main_shutdown()`); shift-click toggles the main window |

`draw_main.cpp:111` `draw_tbar` draws the title bar background: the 275×14 strip at
`titlebar.bmp` (27, l) → dest (0,0), where `l` is 0 (active), 15 (inactive), 29 (windowshade
active) or 42 (windowshade inactive).

The shade button's art comes from a different row when the window is already shaded:
`draw_tbuttons` uses row 27 instead of row 18 when `config_windowshade` is set.

The classic base skin's `titlebar.bmp` is 344×87 and holds all of it:

| file region | contents |
|---|---|
| (0,0)-(26,8) | the app icon, minimize and close buttons, normal |
| (0,9)-(26,17) | the same three, pressed |
| (0,18)-(8,26) | the shade button, normal; (9,18) pressed |
| (0,27)-(17,35) | the shade button in shade mode, normal and pressed |
| (0,36)-(26,43) | the shade-mode position slider and its three knob shapes |
| (27,0)-(301,13) | the 275-wide title bar strip, active |
| (27,15)-(301,28) | the strip, inactive |
| (27,29)-(301,42) | the strip, windowshade active (it carries the mini transport buttons) |
| (27,42)-(301,55) | the strip, windowshade inactive |

### The menu

`Winamp.rc:1310` `WINAMP_MAIN` is the application's main menu; the original opens it from the
tray icon (`main_wndproc.cpp:64`). Its structure:

```
About Winamp... (Ctrl+F1)
-
Play >
    File... (L) | URL... (Ctrl+L) | Folder... (Shift+L) | - | Bookmark > ((no bookmarks))
View file info... (Alt+3)
Bookmarks > (Edit bookmarks... | Add current as bookmark | -)
-
Main Window (Alt+W) | Playlist Editor (Alt+E) | Equalizer (Alt+G) | Video (Alt+V)
-
Options >
    Preferences... (Ctrl+P) | Skins > (Skin Browser... | << Get more skins! >> | - | Winamp Classic)
    - | Time elapsed | Time remaining | - | Always On Top | Double Size | EasyMove | - | Repeat | Shuffle
Playback >
    Previous | Play | Pause | Stop | Next | - | Stop w/ fadeout | Stop after current |
    Back 5 seconds | Fwd 5 seconds | Start of list | End of list | 10 tracks back | 10 tracks fwd |
    - | Jump to time | Jump to file
Visualization > (Start/Stop plug-in | Configure plug-in... | Select plug-in...)
Skins > (Skin Browser... | << Get more skins! >> | - | Winamp Classic)
-
Winamp Help (F1)
-
Exit (Alt+F4)
```

The command ids are in `resource.h` (`WINAMP_FILE_PLAY` 40021, `WINAMP_OPTIONS_AOT` 40019,
`WINAMP_OPTIONS_DSIZE` 40165, `WINAMP_OPTIONS_EASYMOVE` 40186, and so on).

### The windowshade bar

The classic's shaded main window is 275×14:

| part | rectangle | source |
|---|---|---|
| title bar strip | (0,0) 275×14 | `titlebar.bmp` (27, 29) active, (27, 42) inactive |
| small clock | (126,4) 32×6, digits 5×6 | `text.bmp` (`draw_main.cpp:215`, `draw_main.cpp:252`) |
| analyser box | (78,4) 38×7 | the classic renders the vis there (`Ui.cpp:214`) |
| mini transport buttons | (167,3) 10 px apart: previous, play, pause, stop, next | the strip's art (`Ui.cpp:222`) |
| mini position slider | (226,4) 17×7, the knob 3 px at (17+a*3, 36) | `titlebar.bmp` (`draw_main.cpp:452`) |
| shade and close buttons | (254,3) and (264,3) | the shaded-mode art (0,27) and the close art (18,0) |

There is no minimize button in shade mode and no song title: the classic's shade bar shows the
analyser where the title would be.

## Approaches considered

### Where the menu is drawn

- **A1 — a real popup window (chosen).** The host opens a borderless window at the button's
  screen position, sized to the menu, and draws the menu into it. A click outside or Escape
  dismisses it. This is what the original does (`DoTrackPopup`), the menu is never clipped,
  and submenus fly out to the right as the original's do. The window holds the whole menu
  tree, because a platform that cannot place a window would pile one window per level on top
  of the others.
- A2 — an overlay painted into the main window's own 275×116 surface. Much less host work, but
  the menu is clipped by the window and covers the window it belongs to.
- A3 — a native OS menu. winit has no menu API, so this needs per-platform code and does not
  look classic. Rejected.

### How much of the original menu is ported

- **B1 — the full tree, unsupported leaves disabled (chosen).** Every leaf from `Winamp.rc` is
  present. The leaves rustamp cannot perform are drawn disabled, which is how the original
  itself marks unavailable items.
- B2 — only the leaves rustamp performs today. No dead entries, but the tree shrinks and the
  menu stops matching the original.

### The accelerators and the shade bar

The user chose live accelerator bindings and the full classic shade bar. Both are part of the
design below.

## The design

### 1. Title bar chrome

`MainLayout` (`crates/wa-ui/src/windows/main.rs`) grows four rectangles:

```rust
pub menu_button: Rect,    // (6, 3, 9, 9)
pub minimize_button: Rect, // (244, 3, 9, 9)
pub shade_button: Rect,    // (254, 3, 9, 9)
pub close_button: Rect,    // (264, 3, 9, 9)
```

The hit areas are the 9×9 art rectangles. The original's minimize rectangle is one pixel wider
(244–253 inclusive); rustamp uses the art rectangle, which is the visible button.

`HitTarget` (`crates/wa-ui/src/model.rs`) grows four variants: `MenuButton`, `MinimizeButton`,
`ShadeButton`, `CloseButton`. `main_hit_test` returns them before the generic `TitleBar`
target, so the title bar's drag handle does not swallow the buttons. `main_action` maps them to
no `UiAction`: like the equalizer and playlist toggles, the host handles them.

The title bar background is drawn from the strip, not from the whole bitmap:

```rust
let l = match (active, shaded) {
    (true, false) => 0,
    (false, false) => 15,
    (true, true) => 29,
    (false, true) => 42,
};
skin.cut("titlebar.bmp", 27, l, 275, 14)
```

`active` is whether the main window has the focus. The host tracks that from winit's
`WindowEvent::Focused` and passes it to `render_main`. While the main window's own menu is
open the window stays "active", because the original keeps the owner of a popup highlighted.

**The art rule.** The classic button art lives in the first 27 columns of `titlebar.bmp`, which
only exist in the classic 344×87 layout. The lookup is therefore:

```rust
/// The classic title bar art, when the skin has it.
struct TitleBarArt {
    icon: Sprite,      // (0, 0) 9×9, pressed (0, 9)
    minimize: Sprite,  // (9, 0) 9×9, pressed (9, 9)
    shade: Sprite,     // (0, 18) 9×9, pressed (9, 18); shaded (0, 27)/(9, 27)
    close: Sprite,     // (18, 0) 9×9, pressed (18, 9)
}
```

`ActiveSkin::title_bar_art()` returns it when `titlebar.bmp` is at least 302×44 (the shade
strip needs row 42 and the mini slider needs row 36) and the four cuts succeed; otherwise
`None`.

**The title bar background rule.** Three cases, in order:

1. the skin has a classic `titlebar.bmp` (≥ 302×44): the strip is cut at (27, l) and drawn;
2. the skin has any other `titlebar.bmp` (the Winamp 5 default skin's plain 275×14 bar): the
   whole bitmap is drawn, as today;
3. the skin has none: the palette fill and the centred title, as today.

**The fallback buttons.** When there is no classic art, rustamp draws the four buttons with the
built-in palette: the app icon as a filled square, minimize as `_`, shade as `▲` and close as
`X`, in the 9×9 rectangles.

The pressed state is drawn over the normal state while the button is held down, exactly as
`draw_tbuttons` does.

### 2. The main menu

A new module `crates/wa-ui/src/menu.rs` holds the tree, the layout and the drawing. The tree is
built from the current state, because several leaves are checkable:

```rust
pub enum MenuItem {
    /// A leaf that performs an action.
    Command(MenuCommand),
    /// A leaf with a submenu.
    Submenu { command: MenuCommand, items: Vec<MenuItem> },
    /// A separator.
    Separator,
}

pub enum MenuCommand {
    About, PlayFile, PlayUrl, PlayFolder, PlayBookmarkNone, ViewFileInfo,
    EditBookmarks, AddCurrentBookmark, MainWindow, PlaylistEditor, Equalizer, Video,
    Preferences, SkinBrowser, GetMoreSkins, WinampClassic, TimeElapsed, TimeRemaining,
    AlwaysOnTop, DoubleSize, EasyMove, Repeat, Shuffle, Previous, Play, Pause, Stop, Next,
    StopWithFadeout, StopAfterCurrent, BackFiveSeconds, ForwardFiveSeconds, StartOfList,
    EndOfList, TenTracksBack, TenTracksForward, JumpToTime, JumpToFile,
    VisualizationToggle, ConfigureVisualization, SelectVisualization, Help, Exit,
}
```

Each command carries its label (`StringId`), its accelerator hint and its state.

**The mapping.** Every leaf of the original tree, with what rustamp does:

| original leaf | rustamp | state |
|---|---|---|
| About Winamp... | — | disabled |
| Play > File... (L) | open the file dialog, add the files, play the first one | enabled |
| Play > URL... (Ctrl+L) | — | disabled |
| Play > Folder... (Shift+L) | — | disabled |
| Play > Bookmark > (no bookmarks) | — | disabled |
| View file info... (Alt+3) | — | disabled |
| Bookmarks > Edit bookmarks... | — | disabled |
| Bookmarks > Add current as bookmark | — | disabled |
| Main Window (Alt+W) | — | disabled (no tray icon to restore it) |
| Playlist Editor (Alt+E) | show/hide the playlist window | enabled |
| Equalizer (Alt+G) | show/hide the equalizer window | enabled |
| Video (Alt+V) | — | disabled |
| Options > Preferences... (Ctrl+P) | — | disabled |
| Options > Skins > Skin Browser... (Alt+S) | open a skin file dialog and load the skin | enabled |
| Options > Skins > << Get more skins! >> | — | disabled |
| Options > Skins > Winamp Classic | load the embedded default skin | enabled |
| Options > Time elapsed (Ctrl+T) | show the elapsed time | enabled, checked when the mode is elapsed |
| Options > Time remaining (Ctrl+T) | show the remaining time | enabled, checked when the mode is remaining |
| Options > Always On Top (Ctrl+A) | raise the windows above the others | enabled, checked |
| Options > Double Size (Ctrl+D) | double the window scale | enabled, checked |
| Options > EasyMove (Ctrl+E) | drag the window from its background | enabled, checked |
| Options > Repeat (R) | cycle the repeat mode | enabled, checked when the repeat mode is not off |
| Options > Shuffle (S) | toggle shuffle | enabled, checked |
| Playback > Previous (Z) | previous track | enabled |
| Playback > Play (X) | play | enabled |
| Playback > Pause (C) | pause | enabled |
| Playback > Stop (V) | stop | enabled |
| Playback > Next (B) | next track | enabled |
| Playback > Stop w/ fadeout (Shift+V) | — | disabled |
| Playback > Stop after current (Ctrl+V) | — | disabled |
| Playback > Back 5 seconds (Left) | seek five seconds back | enabled |
| Playback > Fwd 5 seconds (Right) | seek five seconds forward | enabled |
| Playback > Start of list (Ctrl+Z) | play the first playlist entry | enabled |
| Playback > End of list (Ctrl+B) | play the last playlist entry | enabled |
| Playback > 10 tracks back (Num. 1) | play ten entries back | enabled |
| Playback > 10 tracks fwd (Num. 3) | play ten entries forward | enabled |
| Playback > Jump to time (Ctrl+J) | — | disabled |
| Playback > Jump to file (J) | — | disabled |
| Visualization > Start/Stop plug-in (Ctrl+Shift+K) | show/hide the visualisation window | enabled |
| Visualization > Configure plug-in... (Alt+K) | — | disabled |
| Visualization > Select plug-in... (Ctrl+K) | — | disabled |
| Skins > (as Options > Skins) | as above | as above |
| Winamp Help (F1) | — | disabled |
| Exit (Alt+F4) | quit the application | enabled |

"Checked" means the current state: "Time elapsed" and "Time remaining" are mutually exclusive,
and Always On Top, Double Size and EasyMove start unchecked, as in the original.

`Time elapsed` and `Time remaining` need a setter, so `UiAction` grows `SetTimeMode(TimeMode)`
alongside the existing `ToggleTimeMode`.

### 3. The menu popup window

The host owns the popup. It is **one** window that holds every open level of the menu tree.

```rust
struct MenuPopup {
    window: Window,
    surface: Surface<OwnedDisplayHandle, OwnedWindowHandle>,
    levels: Vec<MenuLevel>,  // the open levels, the root first
    button: (i32, i32),       // the menu button's place on the screen, in physical pixels
    origin: (i32, i32),       // the tree's origin, in logical pixels from the button
}

struct MenuLevel {
    items: Vec<MenuItem>,     // the items of this level
    path: Vec<usize>,         // the item indices from the root to this level
    hovered: Option<usize>,
    layout: MenuLayout,
    offset: (i32, i32),       // the level's offset from the menu button, in logical pixels
}
```

The host holds `menu: Option<MenuPopup>`.

**Why one window.** The original opens one native menu window per level and cascades them.
winit cannot do that on every platform: Wayland has no way to place a window, so every popup
would land wherever the compositor puts it, and the levels would pile up on top of each other.
One window for the whole tree keeps the levels in their own places on every platform: the root
at the button and each submenu beside the entry that opened it.

**Opening.** Clicking the menu button builds the tree from the current model and host state,
lays it out, and creates a borderless window at the button's bottom-left corner in screen
coordinates: the main window's outer position plus `(6, 12)` in logical pixels, times the full
logical scale (the user's scale times the display's scale factor). The window is as large as
the menu needs, and the position is clamped to the monitor's bounds, since winit exposes no
work area. On a platform that cannot place a window the compositor decides where it goes; the
tree's own layout stays correct either way.

The popup is created with `with_active(true)` so it takes the key focus. winit has no way to
move the focus back, so the focus return is whatever the OS does when the popup is destroyed.

**Growing.** A submenu opens beside its parent, so the tree grows to the right. The host
resizes the popup window to the tree's bounds when a level opens or closes: the window's size
hints say that the window is exactly as big as the tree, and the window is moved when the
tree's origin moves (a submenu that opens to the left of the button pulls the window with it).
A submenu that would not fit on the screen opens to the left of its parent instead.

**Layout.** The menu's size in logical pixels:

- border 1 px;
- item height 11 px, separator 3 px;
- left padding 3 px, a 7 px check column, the label, then the accelerator hint right-aligned;
- a 5 px arrow column for items with a submenu;
- the width is the widest label plus its accelerator, at least 60 px.

The menu is drawn with the built-in palette: `panel` for the background, `background` for the
border and the separators, `text` for the labels, `dim_text` for the accelerator hints and the
disabled items, `button_active` for the highlighted item and `button_text` for its label.
Checked items get a `✓` in the check column.

**Input.** The host routes the events of a popup window to the menu:

- a click on an item with a submenu opens the submenu popup to the right of the item;
- a click on a leaf performs it and closes every popup;
- a click on another window closes every popup and is consumed, so it does not also press the
  widget underneath;
- the popup losing the key focus closes every popup;
- `Escape` closes every popup;
- `Up`/`Down` move the highlight and `Enter` performs the highlighted leaf;
- moving the pointer over an item highlights it, and hovering an item with a submenu opens
  that submenu, as the original's menus do.

While the menu is open the popup owns the keyboard, so the application's own shortcuts do not
reach the player. The original behaves the same way: the system menu owns the keyboard.

The popup is drawn with the software canvas. The GPU path (`draw_window_gpu`) is built per
window kind and would need a second quad builder for the menu; the menu is small and
short-lived, so it uses the software path and the pixels are identical. The popup draws
through the same softbuffer `Context` as the windows: a second context would open a second
connection to the display, which the Wayland backend cannot share with the event loop.

### 4. The windowshade bar

The shade button needs a layout of its own: today the host resizes the window to the title bar
height but the main window still draws the full 275×116 layout.

Shaded, the main window is 275×14 and shows:

- the title bar strip at `titlebar.bmp` (27, 29) active or (27, 42) inactive, which carries the
  mini transport buttons' art;
- the small clock at (126,4) 32×6, drawn with the skin's 5×6 text font
  (`ActiveSkin::sprite_font(FontKind::Text)`); a skin without one falls back to the built-in
  font, drawn in the same box;
- the analyser box at (78,4) 38×7, where rustamp draws its band levels small;
- the five mini transport buttons: previous (167,3) 9×9, play (176,3), pause (186,3), stop
  (195,3), next (204,3), each 10 px apart, hit-tested and acting like the main window's
  transport buttons;
- the mini position slider at (226,4) 17×7, the track from `titlebar.bmp` (0,36) and the knob
  from (17+a*3, 36) with a = 0, 1 or 2 by position; dragging it seeks;
- the shade button at (254,3) with the shaded-mode art (`titlebar.bmp` (0,27) normal, (9,27)
  pressed) and the close button at (264,3);
- no minimize button, as in the classic.

The host already has `shaded` per window and `toggle_shade`; the renderer grows a shaded
variant of the main window. When the main window is shaded or minimised, the three windows
below it move up to its new bottom edge, the way the classic stacks them.

### 5. Actions and plumbing

The menu's leaves resolve to two kinds of outcome:

```rust
enum MenuOutcome {
    /// The application handles it.
    App(UiAction),
    /// The host handles it.
    Host(HostAction),
}
```

`HostAction` covers what only the host can do: open the file dialog and play the first file,
open the skin dialog, load the embedded default skin, raise or lower the windows, double the
scale, toggle easy move, show or hide a window, seek a number of seconds, play a playlist
entry by offset, quit.

The host already has the pieces: `open_files_dialog` (`host.rs:825`), `toggle_window_visible`
(`host.rs:1024`), `cycle_skins` (`host.rs:646`), `seek_relative` (`host.rs:963`).

New in the host:

- `always_on_top: bool` — the windows' `WindowLevel` is set when it changes, on every window.
- `double_size: bool` — the effective scale is `user_scale × display_scale × 2` when it is on.
  Changing it re-runs `docked_layout` with the main window's current position as the origin,
  so the user's arrangement is kept and the stack's offsets scale with it.
- `easy_move: bool` — when it is on, a drag that starts on the main window's background moves
  the window. Interactive widgets (the time display, the sliders, the buttons, the toggles)
  keep their own behaviour.
- `minimize()` — `Window::minimize()` on the main window. On macOS the miniaturised window
  goes to the Dock, which restores it.
- `quit()` — `event_loop.exit()`.

The application side grows `UiAction::SetTimeMode(TimeMode)`.

The "play the first chosen file", "ten entries back" and "end of list" leaves are computed in
the host from the model and dispatched as the existing `UiAction::PlayIndex`.

### 6. The accelerators

The hints the menu shows are live bindings. The host already binds `z`, `x`, `c`, `v`, `b`,
`s`, `r`, `Ctrl+Shift+S`, the space bar and the arrow keys; the change adds the original's
remaining ones:

| binding | action |
|---|---|
| `L` | play file |
| `Ctrl+L` | — (the URL leaf is disabled) |
| `Shift+L` | — (the folder leaf is disabled) |
| `Alt+3` | — (the file info leaf is disabled) |
| `Alt+W` | — (the main window leaf is disabled) |
| `Alt+E` | show/hide the playlist window |
| `Alt+G` | show/hide the equalizer window |
| `Alt+V` | — (the video leaf is disabled) |
| `Ctrl+P` | — (the preferences leaf is disabled) |
| `Alt+S` | the skin browser |
| `Ctrl+T` | toggle the time mode, as the original's hint says |
| `Ctrl+A` | toggle always on top |
| `Ctrl+D` | toggle double size |
| `Ctrl+E` | toggle easy move |
| `Ctrl+Z` | play the first playlist entry |
| `Ctrl+B` | play the last playlist entry |
| `Num. 1` / `Num. 3` | play ten entries back / forward |
| `Left` / `Right` | seek five seconds back / forward |
| `Ctrl+Shift+K` | show/hide the visualisation window |
| `Alt+K`, `Ctrl+K` | — (the plug-in leaves are disabled) |
| `F1` | — (the help leaf is disabled) |
| `Alt+F4` | quit |

The arrow keys seek five seconds, as the original's menu advertises; rustamp seeks ten today.
The binding for a leaf that is disabled is not installed, so a hint and a binding always agree.

### 7. Strings

Every menu label is a `StringId` with an entry in `crates/wa-ui/locales/en.toml` and
`de.toml`. The labels are the original's, with the accelerators moved to a separate column
rather than embedded in the text:

`menu_about`, `menu_play`, `menu_file`, `menu_url`, `menu_folder`, `menu_bookmark`,
`menu_no_bookmarks`, `menu_view_file_info`, `menu_bookmarks`, `menu_edit_bookmarks`,
`menu_add_bookmark`, `menu_main_window`, `menu_playlist_editor`, `menu_equalizer`,
`menu_video`, `menu_options`, `menu_preferences`, `menu_skins`, `menu_skin_browser`,
`menu_get_more_skins`, `menu_winamp_classic`, `menu_time_elapsed`, `menu_time_remaining`,
`menu_always_on_top`, `menu_double_size`, `menu_easy_move`, `menu_repeat`, `menu_shuffle`,
`menu_playback`, `menu_previous`, `menu_play`, `menu_pause`, `menu_stop`, `menu_next`,
`menu_stop_fadeout`, `menu_stop_after_current`, `menu_back_5_seconds`,
`menu_forward_5_seconds`, `menu_start_of_list`, `menu_end_of_list`, `menu_10_back`,
`menu_10_forward`, `menu_jump_to_time`, `menu_jump_to_file`, `menu_visualization`,
`menu_start_stop_plug_in`, `menu_configure_plug_in`, `menu_select_plug_in`, `menu_help`,
`menu_exit`.

### 8. Tests

- The menu tree: the ported tree has the original's shape — the same leaves in the same order,
  with the same submenus. A test compares the tree against the expected list.
- The menu layout: the computed size fits the longest label, and a hit test maps a coordinate
  to the right item.
- The title bar buttons: `main_hit_test` returns the four new targets at the classic
  coordinates, and the buttons win over the title bar's drag handle.
- The art rule: a skin with a 344×87 `titlebar.bmp` yields the four sprites; a skin with a
  275×14 `titlebar.bmp` yields none, so the fallback drawing is used.
- The shaded layout: the shaded main window draws the shade strip, the small clock and the
  five mini transport buttons, and the mini position slider's knob moves with the position.
- The accelerators: every enabled leaf's accelerator is bound, and every bound accelerator
  belongs to an enabled leaf.
- The host's new actions are covered where they can be without a window system: the tree's
  outcome mapping (which leaves are enabled, which are disabled) is a pure function and is
  tested.

## What is left to the builder

- The exact look of the drawn menu (the metrics above are the starting point; the palette
  colours are fixed).
- Whether the popup window takes the focus on macOS, and what happens when the main window is
  hidden while a popup is open.
- The German translations of the new labels, following the existing `de.toml` style.
