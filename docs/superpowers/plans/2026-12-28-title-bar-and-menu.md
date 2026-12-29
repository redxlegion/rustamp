# Title bar and menu Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give the main window the chrome the original has — a menu button at the top left that opens the original's main menu in a popup window, and minimize, shade and close buttons at the top right — all drawn from the original's own art and geometry, with the shade button opening the classic's windowshade bar.

**Architecture:** The menu becomes a pure model (`crates/wa-ui/src/menu.rs`): a command tree ported leaf by leaf from `Winamp.rc`, a layout, a hit test and a drawing routine, none of which need a window. The host owns the popups: it turns the tree into one borderless window per open level, draws the menu into it with the software canvas, and routes that window's input back to the model. The title bar buttons are four rectangles in the main window's layout, four new `HitTarget` variants and an art lookup that finds the classic button art in a skin's `titlebar.bmp`; a skin without that art falls back to the built-in palette. The shade button opens a second main-window layout, 275×14, with the classic's clock, analyser, mini transport buttons and mini position slider.

**Tech Stack:** Rust 1.89 / edition 2024, winit 0.30, softbuffer, `wa-skin` (classic sprite parsing), `wa-ui` (retained model + `Canvas` trait), zip + `png` (test fixtures only).

**Spec:** `docs/superpowers/specs/2026-12-28-title-bar-and-menu-design.md` — the plan argues from the spec, so the spec travels with it; executors read both.

## Global Constraints

- `#![forbid(unsafe_code)]` everywhere except the `wa-ui` host module and `wa-plugin-host`; the menu module is not exempt.
- MSRV 1.89, edition 2024; `cargo clippy --workspace --all-targets -- -D warnings` must be clean, so every cast needs a targeted `#[allow]`.
- Every user-visible string goes through `StringId` and the `en`/`de` locale tables; no literal user-visible text in the code.
- The original is read-only reference (`../winamp/Src/Winamp/`); never modify it, and never copy its code — port the behaviour, write the code here.
- The windows are undecorated: the title bar is the only chrome, and it is drawn by rustamp.
- The gate before any task is called done: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` all green.
- Commits go through the eval `commit` namespace only (`commit.draft({ repo: "../winamp-rs" })`, `d.take(path)` one path at a time, `d.commit(subject, [body])`) — never `git add` or `git commit -a`.

## Review Focus

The spec implies these input classes; no task's tests exercise them until the listed task pins them.

1. **A skin whose `titlebar.bmp` is 275×14 (the Winamp 5 default skin, which is in this repo's own fixtures).** Expected: the four buttons are still drawn, with the built-in fallback art, and the title bar is not stretched. *(Task 5 — the art-rule test.)*
2. **A skin with no `titlebar.bmp` at all.** Expected: the same fallback, and the title text stays centred. *(Task 5.)*
3. **A click outside the open menu.** Expected: the menu closes and the click does not also press the widget underneath it. *(Task 7 — the pure "which popup does this point belong to" helper.)*
4. **The menu button clicked twice.** Expected: the second click closes the menu instead of opening a second one. *(Task 7 — the toggle in the pure menu-state helper.)*
5. **A menu opened near the edge of the screen.** Expected: the whole menu stays on screen. *(Task 7 — the pure position helper.)*
6. **The main window losing the key focus while the menu is open.** Expected: the menu closes, so the application is never left with an invisible menu. *(Task 7 — the host closes the popups on `Focused(false)`.)*
7. **A playlist with one entry, and "10 tracks back" chosen.** Expected: nothing happens and nothing panics. *(Task 8 — the offset is clamped to the playlist length.)*
8. **The main window minimized or shaded while the menu is open.** Expected: the menu closes, so the popup is not left floating over nothing. *(Task 8.)*

---

## File Structure

**New files**

- `crates/wa-ui/src/menu.rs` — the menu model: the command tree ported from `Winamp.rc`, each command's label, accelerator and state, the binding table, the layout, the hit test and the drawing.
- `crates/wa-ui/tests/menu.rs` — the menu's tests: the tree's shape, the states, the layout, the hit test, the drawing.
- `crates/wa-ui/tests/support/mod.rs` — the shared test helpers (`bmp24`, `make_zip`) moved out of `crates/wa-ui/tests/classic_render.rs`, so the menu and skin tests can build a classic skin archive in memory.

**Modified files**

- `crates/wa-ui/src/lib.rs` — declare `pub mod menu;` and re-export the menu's public types.
- `crates/wa-ui/src/model.rs` — `HitTarget::{MenuButton, MinimizeButton, ShadeButton, CloseButton}` and `UiAction::SetTimeMode(TimeMode)`.
- `crates/wa-ui/src/app.rs` — handle `UiAction::SetTimeMode`.
- `crates/wa-ui/src/active.rs` — `TitleBarArt` and `ActiveSkin::title_bar_art()`.
- `crates/wa-ui/src/windows/main.rs` — the four title bar rectangles, the hit test, the title bar drawing, and the whole shaded layout (`SHADE_WINDOW_SIZE`, `ShadeLayout`, `shade_layout`, `main_shade_hit_test`, `main_shade_action`, `render_main_shaded`).
- `crates/wa-ui/src/host.rs` — the menu popups, the title bar button handling, always-on-top, double size, easy move, the accelerator table and the popup position helpers.
- `crates/wa-ui/src/strings.rs` — the menu's `StringId` variants, the `ALL` list and the `key()` mapping.
- `crates/wa-ui/locales/en.toml`, `crates/wa-ui/locales/de.toml` — the menu's labels.
- `crates/wa-ui/tests/main_window.rs` — the title bar and shade tests.
- `crates/wa-ui/tests/classic_render.rs` — use the shared `support` module instead of its own `bmp24`/`make_zip`.
- `crates/wa-ui/tests/app.rs` — the `SetTimeMode` test.
- `crates/wa-ui/tests/host_logic.rs` — the host's pure helpers.
- `crates/wa-ui/tests/reference/windows.png` — regenerated in Task 5, because the main window's pixels change.

---

### Task 1: The time mode action

The menu's "Time elapsed" and "Time remaining" entries set the time mode; the application owns it, so the action comes first.

**Files:**
- Modify: `crates/wa-ui/src/model.rs` (`UiAction`)
- Modify: `crates/wa-ui/src/app.rs` (`UiApp::handle_action`)
- Test: `crates/wa-ui/tests/app.rs`

**Interfaces:**
- Consumes: nothing.
- Produces: `UiAction::SetTimeMode(TimeMode)`; `UiApp::handle_action(UiAction::SetTimeMode(mode))` sets `model.time_mode` and returns `Ok(())`.

- [ ] **Step 1: Write the failing test**

In `crates/wa-ui/tests/app.rs`, next to the other transport tests:

```rust
#[test]
fn setting_the_time_mode_switches_the_clock() {
    let _guard = APP_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = app();

    app.handle_action(UiAction::SetTimeMode(TimeMode::Remaining))
        .expect("set remaining");
    assert_eq!(app.model().time_mode, TimeMode::Remaining);

    app.handle_action(UiAction::SetTimeMode(TimeMode::Elapsed))
        .expect("set elapsed");
    assert_eq!(app.model().time_mode, TimeMode::Elapsed);
}
```

`TimeMode` is exported from `wa_ui`; import it with the other `wa_ui` names.

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test app setting_the_time_mode_switches_the_clock`
Expected: FAIL — `UiAction::SetTimeMode` does not exist (a compile error in the test).

- [ ] **Step 3: Implement the action**

In `crates/wa-ui/src/model.rs`, add to `UiAction`:

```rust
    /// Show the elapsed or the remaining time.
    SetTimeMode(TimeMode),
```

In `crates/wa-ui/src/app.rs`, in `handle_action`, next to the `ToggleTimeMode` arm:

```rust
            UiAction::SetTimeMode(mode) => {
                self.model.time_mode = mode;
                Ok(())
            }
```

- [ ] **Step 4: Run the test to verify it passes**

Run: `cargo test -p wa-ui --test app setting_the_time_mode_switches_the_clock`
Expected: PASS.

- [ ] **Step 5: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 6: Commit**

```
subject: Set the time display mode from an action
body: The menu's "Time elapsed" and "Time remaining" entries set the clock; the application owns the time mode.
```

---

### Task 2: The menu strings

Every menu label is a `StringId`; the existing tests fail until every locale has an entry for it.

**Files:**
- Modify: `crates/wa-ui/src/strings.rs`
- Modify: `crates/wa-ui/locales/en.toml`
- Modify: `crates/wa-ui/locales/de.toml`

**Interfaces:**
- Consumes: nothing.
- Produces: the `StringId` variants listed below, each with the matching `key()` and an entry in both locale files.

- [ ] **Step 1: Write the failing test**

The existing tests in `crates/wa-ui/tests/strings.rs` already fail when a `StringId` has no text:

```rust
#[test]
fn english_entries_are_not_empty() { … }   // every StringId::ALL has English text
#[test]
fn german_table_differs_from_english() { … } // every StringId::ALL has German text
```

Add to `crates/wa-ui/tests/strings.rs`:

```rust
#[test]
fn the_menu_labels_exist() {
    let strings = Strings::load("en", &empty_dir());
    for id in StringId::ALL.iter().filter(|id| id.key().starts_with("menu_")) {
        assert_ne!(strings.lookup(*id), "", "{} has no English text", id.key());
    }
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test strings the_menu_labels_exist`
Expected: PASS trivially (no `menu_` ids yet) — the real check is Step 5. Add the variants now; the test then guards them.

- [ ] **Step 3: Add the `StringId` variants**

In `crates/wa-ui/src/strings.rs`, add these variants to the enum, to `StringId::ALL` (in the same order) and to the `key()` match (each key is the variant's snake_case name):

| Variant | Key | English text |
| --- | --- | --- |
| `MenuAbout` | `menu_about` | `About Winamp...` |
| `MenuPlay` | `menu_play` | `Play` |
| `MenuFile` | `menu_file` | `File...` |
| `MenuUrl` | `menu_url` | `URL...` |
| `MenuFolder` | `menu_folder` | `Folder...` |
| `MenuBookmark` | `menu_bookmark` | `Bookmark` |
| `MenuNoBookmarks` | `menu_no_bookmarks` | `(no bookmarks)` |
| `MenuViewFileInfo` | `menu_view_file_info` | `View file info...` |
| `MenuBookmarks` | `menu_bookmarks` | `Bookmarks` |
| `MenuEditBookmarks` | `menu_edit_bookmarks` | `Edit bookmarks...` |
| `MenuAddBookmark` | `menu_add_bookmark` | `Add current as bookmark` |
| `MenuMainWindow` | `menu_main_window` | `Main Window` |
| `MenuPlaylistEditor` | `menu_playlist_editor` | `Playlist Editor` |
| `MenuEqualizer` | `menu_equalizer` | `Equalizer` |
| `MenuVideo` | `menu_video` | `Video` |
| `MenuOptions` | `menu_options` | `Options` |
| `MenuPreferences` | `menu_preferences` | `Preferences...` |
| `MenuSkins` | `menu_skins` | `Skins` |
| `MenuSkinBrowser` | `menu_skin_browser` | `Skin Browser...` |
| `MenuGetMoreSkins` | `menu_get_more_skins` | `<< Get more skins! >>` |
| `MenuWinampClassic` | `menu_winamp_classic` | `Winamp Classic` |
| `MenuTimeElapsed` | `menu_time_elapsed` | `Time elapsed` |
| `MenuTimeRemaining` | `menu_time_remaining` | `Time remaining` |
| `MenuAlwaysOnTop` | `menu_always_on_top` | `Always On Top` |
| `MenuDoubleSize` | `menu_double_size` | `Double Size` |
| `MenuEasyMove` | `menu_easy_move` | `EasyMove` |
| `MenuRepeat` | `menu_repeat` | `Repeat` |
| `MenuShuffle` | `menu_shuffle` | `Shuffle` |
| `MenuPlayback` | `menu_playback` | `Playback` |
| `MenuPrevious` | `menu_previous` | `Previous` |
| `MenuPlayItem` | `menu_play_item` | `Play` |
| `MenuPause` | `menu_pause` | `Pause` |
| `MenuStop` | `menu_stop` | `Stop` |
| `MenuNext` | `menu_next` | `Next` |
| `MenuStopFadeout` | `menu_stop_fadeout` | `Stop w/ fadeout` |
| `MenuStopAfterCurrent` | `menu_stop_after_current` | `Stop after current` |
| `MenuBackFiveSeconds` | `menu_back_5_seconds` | `Back 5 seconds` |
| `MenuForwardFiveSeconds` | `menu_forward_5_seconds` | `Fwd 5 seconds` |
| `MenuStartOfList` | `menu_start_of_list` | `Start of list` |
| `MenuEndOfList` | `menu_end_of_list` | `End of list` |
| `MenuTenTracksBack` | `menu_10_back` | `10 tracks back` |
| `MenuTenTracksForward` | `menu_10_forward` | `10 tracks fwd` |
| `MenuJumpToTime` | `menu_jump_to_time` | `Jump to time` |
| `MenuJumpToFile` | `menu_jump_to_file` | `Jump to file` |
| `MenuVisualization` | `menu_visualization` | `Visualization` |
| `MenuStartStopPlugIn` | `menu_start_stop_plug_in` | `Start/Stop plug-in` |
| `MenuConfigurePlugIn` | `menu_configure_plug_in` | `Configure plug-in...` |
| `MenuSelectPlugIn` | `menu_select_plug_in` | `Select plug-in...` |
| `MenuHelp` | `menu_help` | `Winamp Help` |
| `MenuExit` | `menu_exit` | `Exit` |

`MenuPlay` is the root's "Play" submenu; `MenuPlayItem` is the playback entry that starts playback.

- [ ] **Step 4: Add the locale entries**

Add the same keys to `crates/wa-ui/locales/en.toml` with the English text above, and to `crates/wa-ui/locales/de.toml` with the German text:

`menu_about` = `Über Winamp...`, `menu_play` = `Wiedergabe`, `menu_file` = `Datei...`, `menu_url` = `URL...`, `menu_folder` = `Ordner...`, `menu_bookmark` = `Lesezeichen`, `menu_no_bookmarks` = `(keine Lesezeichen)`, `menu_view_file_info` = `Datei-Info...`, `menu_bookmarks` = `Lesezeichen`, `menu_edit_bookmarks` = `Lesezeichen bearbeiten...`, `menu_add_bookmark` = `Aktuelles als Lesezeichen`, `menu_main_window` = `Hauptfenster`, `menu_playlist_editor` = `Wiedergabeliste`, `menu_equalizer` = `Equalizer`, `menu_video` = `Video`, `menu_options` = `Optionen`, `menu_preferences` = `Einstellungen...`, `menu_skins` = `Skins`, `menu_skin_browser` = `Skin-Browser...`, `menu_get_more_skins` = `<< Mehr Skins! >>`, `menu_winamp_classic` = `Winamp Classic`, `menu_time_elapsed` = `Verstrichene Zeit`, `menu_time_remaining` = `Verbleibende Zeit`, `menu_always_on_top` = `Immer im Vordergrund`, `menu_double_size` = `Doppelte Größe`, `menu_easy_move` = `EasyMove`, `menu_repeat` = `Wiederholen`, `menu_shuffle` = `Zufall`, `menu_playback` = `Wiedergabe`, `menu_previous` = `Vorheriger`, `menu_play_item` = `Abspielen`, `menu_pause` = `Pause`, `menu_stop` = `Stopp`, `menu_next` = `Nächster`, `menu_stop_fadeout` = `Stopp mit Ausblenden`, `menu_stop_after_current` = `Stopp nach aktuellem Titel`, `menu_back_5_seconds` = `5 Sekunden zurück`, `menu_forward_5_seconds` = `5 Sekunden vor`, `menu_start_of_list` = `Anfang der Liste`, `menu_end_of_list` = `Ende der Liste`, `menu_10_back` = `10 Titel zurück`, `menu_10_forward` = `10 Titel vor`, `menu_jump_to_time` = `Springe zu Zeit...`, `menu_jump_to_file` = `Springe zu Datei...`, `menu_visualization` = `Visualisierung`, `menu_start_stop_plug_in` = `Plugin starten/stoppen`, `menu_configure_plug_in` = `Plugin einstellen...`, `menu_select_plug_in` = `Plugin auswählen...`, `menu_help` = `Winamp-Hilfe`, `menu_exit` = `Beenden`.

- [ ] **Step 5: Run the gate**

Run: `cargo test -p wa-ui --test strings && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green; the German table differs from the English one.

- [ ] **Step 6: Commit**

```
subject: Add the main menu's labels
body: Every menu entry from the original's Winamp.rc gets a StringId with an English and a German text.
```

---

### Task 3: The menu model

The command tree, ported leaf by leaf from `../winamp/Src/Winamp/Winamp.rc:1309` (`WINAMP_MAIN`).

**Files:**
- Create: `crates/wa-ui/src/menu.rs`
- Modify: `crates/wa-ui/src/lib.rs` (declare the module, re-export the types)
- Test: `crates/wa-ui/tests/menu.rs`

**Interfaces:**
- Consumes: `wa_ui::model::{TimeMode, UiAction, WindowKind}`, `wa_ui::strings::StringId`, `wa_player::RepeatMode`.
- Produces:
  - `pub enum MenuCommand` — one variant per leaf and per submenu of the original's main menu.
  - `pub enum MenuItem { Separator, Command(MenuCommand), Submenu { command: MenuCommand, items: Vec<MenuItem> } }`
  - `pub enum MenuState { Enabled, Checked, Disabled }`
  - `pub struct MenuContext { pub time_mode: TimeMode, pub always_on_top: bool, pub double_size: bool, pub easy_move: bool, pub repeat: RepeatMode, pub shuffle: bool }`
  - `pub enum MenuKey { Character(char), Left, Right, Numpad1, Numpad3 }`
  - `pub struct MenuModifiers { pub control: bool, pub shift: bool, pub alt: bool }`
  - `pub struct Accelerator { pub key: MenuKey, pub modifiers: MenuModifiers }`
  - `pub enum MenuOutcome { Action(UiAction), Host(HostCommand) }`
  - `pub enum HostCommand { OpenFilesAndPlay, OpenSkinDialog, LoadBuiltinSkin, SetAlwaysOnTop(bool), SetDoubleSize(bool), SetEasyMove(bool), ToggleWindow(WindowKind), SeekRelative(f32), PlayOffset(i32), PlayFirst, PlayLast, Quit }`
  - `MenuCommand::label() -> StringId`, `MenuCommand::accelerator_text() -> Option<&'static str>`, `MenuCommand::accelerator() -> Option<Accelerator>`, `MenuCommand::is_supported() -> bool`, `MenuCommand::state(&MenuContext) -> MenuState`
  - `pub fn main_menu(context: &MenuContext) -> Vec<MenuItem>`
  - `pub fn menu_outcome(command: MenuCommand, context: &MenuContext) -> Option<MenuOutcome>`
  - `pub struct MenuBinding { pub accelerator: Accelerator, pub action: MenuBindingAction }`
  - `pub enum MenuBindingAction { Command(MenuCommand), ToggleTimeMode }`
  - `pub const BINDINGS: &[MenuBinding]`

- [ ] **Step 1: Write the failing test**

Create `crates/wa-ui/tests/menu.rs`:

```rust
//! The main menu, ported from the original Winamp's main menu.

use wa_ui::menu::{MenuCommand, MenuContext, MenuItem, MenuState, main_menu, menu_outcome};
use wa_ui::model::TimeMode;
use wa_player::RepeatMode;

fn context() -> MenuContext {
    MenuContext {
        time_mode: TimeMode::Elapsed,
        always_on_top: false,
        double_size: false,
        easy_move: false,
        repeat: RepeatMode::Off,
        shuffle: false,
    }
}

/// The labels of a menu level, in order; a separator is `None`.
fn labels(items: &[MenuItem]) -> Vec<Option<String>> {
    items
        .iter()
        .map(|item| match item {
            MenuItem::Separator => None,
            MenuItem::Command(command) => Some(command.label().key().to_owned()),
            MenuItem::Submenu { command, .. } => Some(command.label().key().to_owned()),
        })
        .collect()
}

#[test]
fn the_root_menu_matches_the_originals_shape() {
    let items = main_menu(&context());
    assert_eq!(
        labels(&items),
        vec![
            Some("menu_about".to_owned()),
            None,
            Some("menu_play".to_owned()),
            Some("menu_view_file_info".to_owned()),
            Some("menu_bookmarks".to_owned()),
            None,
            Some("menu_main_window".to_owned()),
            Some("menu_playlist_editor".to_owned()),
            Some("menu_equalizer".to_owned()),
            Some("menu_video".to_owned()),
            None,
            Some("menu_options".to_owned()),
            Some("menu_playback".to_owned()),
            Some("menu_visualization".to_owned()),
            Some("menu_skins".to_owned()),
            None,
            Some("menu_help".to_owned()),
            None,
            Some("menu_exit".to_owned()),
        ]
    );
}
```

Add the other tests in this task as the steps below introduce the behaviour.

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test menu`
Expected: FAIL — `wa_ui::menu` does not exist.

- [ ] **Step 3: Implement the command tree**

In `crates/wa-ui/src/menu.rs`, write the module with this shape:

```rust
//! The main menu, ported from the original Winamp's main menu.
//!
//! The tree mirrors `WINAMP_MAIN` in the original's `Winamp.rc`: the same leaves, in the
//! same order, under the same submenus. A leaf rustamp cannot perform yet is marked
//! unsupported and drawn disabled, the way the original marks unavailable items.

use wa_player::RepeatMode;

use crate::model::{TimeMode, UiAction, WindowKind};
use crate::strings::StringId;
```

`MenuCommand` has one variant per leaf and per submenu:

`About`, `Play`, `File`, `Url`, `Folder`, `Bookmark`, `NoBookmarks`, `ViewFileInfo`, `Bookmarks`, `EditBookmarks`, `AddBookmark`, `MainWindow`, `PlaylistEditor`, `Equalizer`, `Video`, `Options`, `Preferences`, `Skins`, `SkinBrowser`, `GetMoreSkins`, `WinampClassic`, `TimeElapsed`, `TimeRemaining`, `AlwaysOnTop`, `DoubleSize`, `EasyMove`, `Repeat`, `Shuffle`, `Playback`, `Previous`, `PlayItem`, `Pause`, `Stop`, `Next`, `StopFadeout`, `StopAfterCurrent`, `BackFiveSeconds`, `ForwardFiveSeconds`, `StartOfList`, `EndOfList`, `TenTracksBack`, `TenTracksForward`, `JumpToTime`, `JumpToFile`, `Visualization`, `StartStopPlugIn`, `ConfigurePlugIn`, `SelectPlugIn`, `Help`, `Exit`.

`main_menu(context)` returns the tree, in the original's order:

```
About
---
Play >
    File... | URL... | Folder... | ---
    Bookmark > ((no bookmarks))
View file info...
Bookmarks >
    Edit bookmarks... | Add current as bookmark | ---
---
Main Window | Playlist Editor | Equalizer | Video
---
Options >
    Preferences... | Skins > (Skin Browser... | << Get more skins! >> | --- | Winamp Classic)
    --- | Time elapsed | Time remaining | --- | Always On Top | Double Size | EasyMove | --- | Repeat | Shuffle
Playback >
    Previous | Play | Pause | Stop | Next | ---
    Stop w/ fadeout | Stop after current | Back 5 seconds | Fwd 5 seconds | Start of list | End of list
    | 10 tracks back | 10 tracks fwd | --- | Jump to time | Jump to file
Visualization > (Start/Stop plug-in | Configure plug-in... | Select plug-in...)
Skins > (Skin Browser... | << Get more skins! >> | --- | Winamp Classic)
---
Winamp Help
---
Exit
```

The "Skins" submenu appears twice — under Options and at the root — and both are built from the same four items.

- [ ] **Step 4: Implement the labels, accelerators and states**

`MenuCommand::label()` returns the `StringId` from Task 2's table (`MenuPlay` for the `Play` submenu, `MenuPlayItem` for the playback entry, and so on).

`MenuCommand::accelerator_text()` returns the accelerator exactly as the original writes it after the tab, or `None`:

| Command | Text | Command | Text |
| --- | --- | --- | --- |
| `About` | `Ctrl+F1` | `TimeElapsed` | `Ctrl+T toggles` |
| `File` | `L` | `TimeRemaining` | `Ctrl+T toggles` |
| `Url` | `Ctrl+L` | `AlwaysOnTop` | `Ctrl+A` |
| `Folder` | `Shift+L` | `DoubleSize` | `Ctrl+D` |
| `ViewFileInfo` | `Alt+3` | `EasyMove` | `Ctrl+E` |
| `EditBookmarks` | `Ctrl+Alt+I` | `Repeat` | `R` |
| `AddBookmark` | `Ctrl+Alt+B` | `Shuffle` | `S` |
| `MainWindow` | `Alt+W` | `Previous` | `Z` |
| `PlaylistEditor` | `Alt+E` | `PlayItem` | `X` |
| `Equalizer` | `Alt+G` | `Pause` | `C` |
| `Video` | `Alt+V` | `Stop` | `V` |
| `Preferences` | `Ctrl+P` | `Next` | `B` |
| `SkinBrowser` | `Alt+S` | `StopFadeout` | `Shift+V` |
| `Previous` | `Z` | `StopAfterCurrent` | `Ctrl+V` |
| `BackFiveSeconds` | `Left` | `ForwardFiveSeconds` | `Right` |
| `StartOfList` | `Ctrl+Z` | `EndOfList` | `Ctrl+B` |
| `TenTracksBack` | `Num. 1` | `TenTracksForward` | `Num. 3` |
| `JumpToTime` | `Ctrl+J` | `JumpToFile` | `J` |
| `StartStopPlugIn` | `Ctrl+Shift+K` | `ConfigurePlugIn` | `Alt+K` |
| `SelectPlugIn` | `Ctrl+K` | `Help` | `F1` |
| `Exit` | `Alt+F4` | | |

`MenuCommand::accelerator()` returns the key combination as data, for the host to bind:

```rust
pub struct Accelerator {
    pub key: MenuKey,
    pub modifiers: MenuModifiers,
}
```

`MenuKey::Character` holds a lower-case ASCII letter or the digit; `MenuModifiers` holds the three flags. Examples: `File` → `Character('l')`, no modifiers; `Url` → `Character('l')` with control; `Folder` → `Character('l')` with shift.

`accelerator_text()` and `accelerator()` do not always agree, and the difference is deliberate: `accelerator_text()` is what the original prints next to the label, while `accelerator()` is the combination rustamp binds. A command whose text has no binding returns `None` from `accelerator()` — `Exit` shows `Alt+F4` (the window system's own shortcut; the host quits on the close button instead) and `Help` shows `F1`.

The commands with an accelerator text but **no** binding are: `About`, `Url`, `Folder`, `ViewFileInfo`, `EditBookmarks`, `AddBookmark`, `MainWindow`, `Video`, `Preferences`, `GetMoreSkins`, `StopFadeout`, `StopAfterCurrent`, `JumpToTime`, `JumpToFile`, `ConfigurePlugIn`, `SelectPlugIn`, `Help`, `Exit` — all of them are unsupported, so there is nothing to bind. `TimeElapsed` and `TimeRemaining` share `Ctrl+T toggles`; neither owns a binding (the original's text says "toggles"), and the `ToggleTimeMode` binding performs the toggle instead.

`MenuCommand::is_supported()` returns `false` for exactly: `About`, `Url`, `Folder`, `NoBookmarks`, `ViewFileInfo`, `EditBookmarks`, `AddBookmark`, `MainWindow`, `Video`, `Preferences`, `GetMoreSkins`, `StopFadeout`, `StopAfterCurrent`, `JumpToTime`, `JumpToFile`, `ConfigurePlugIn`, `SelectPlugIn`, `Help`. Every other command is supported.

`MenuCommand::state(context)` returns `Disabled` when the command is not supported, `Checked` when it is one of `TimeElapsed` (when `context.time_mode == TimeMode::Elapsed`), `TimeRemaining` (when `context.time_mode == TimeMode::Remaining`), `AlwaysOnTop` (when `context.always_on_top`), `DoubleSize` (when `context.double_size`), `EasyMove` (when `context.easy_move`), `Repeat` (when `context.repeat != RepeatMode::Off`), `Shuffle` (when `context.shuffle`), and `Enabled` otherwise.

- [ ] **Step 5: Implement the outcomes**

`menu_outcome(command, context)` returns `None` for an unsupported command, and otherwise:

| Command | Outcome |
| --- | --- |
| `File` | `Host(HostCommand::OpenFilesAndPlay)` |
| `SkinBrowser` | `Host(HostCommand::OpenSkinDialog)` |
| `WinampClassic` | `Host(HostCommand::LoadBuiltinSkin)` |
| `AlwaysOnTop` | `Host(HostCommand::SetAlwaysOnTop(!context.always_on_top))` |
| `DoubleSize` | `Host(HostCommand::SetDoubleSize(!context.double_size))` |
| `EasyMove` | `Host(HostCommand::SetEasyMove(!context.easy_move))` |
| `PlaylistEditor` | `Host(HostCommand::ToggleWindow(WindowKind::Playlist))` |
| `Equalizer` | `Host(HostCommand::ToggleWindow(WindowKind::Equalizer))` |
| `StartStopPlugIn` | `Host(HostCommand::ToggleWindow(WindowKind::Visualization))` |
| `TimeElapsed` | `Action(UiAction::SetTimeMode(TimeMode::Elapsed))` |
| `TimeRemaining` | `Action(UiAction::SetTimeMode(TimeMode::Remaining))` |
| `Previous`, `PlayItem`, `Pause`, `Stop`, `Next` | `Action(UiAction::{Previous, Play, Pause, Stop, Next})` |
| `Repeat` | `Action(UiAction::CycleRepeat)` |
| `Shuffle` | `Action(UiAction::ToggleShuffle)` |
| `BackFiveSeconds` | `Host(HostCommand::SeekRelative(-5.0))` |
| `ForwardFiveSeconds` | `Host(HostCommand::SeekRelative(5.0))` |
| `StartOfList` | `Host(HostCommand::PlayFirst)` |
| `EndOfList` | `Host(HostCommand::PlayLast)` |
| `TenTracksBack` | `Host(HostCommand::PlayOffset(-10))` |
| `TenTracksForward` | `Host(HostCommand::PlayOffset(10))` |
| `Exit` | `Host(HostCommand::Quit)` |

- [ ] **Step 6: Implement the binding table**

`BINDINGS` lists every key combination the application performs, in the original's order:

| Accelerator | Action |
| --- | --- |
| `L` | `Command(File)` |
| `Alt+E` | `Command(PlaylistEditor)` |
| `Alt+G` | `Command(Equalizer)` |
| `Alt+S` | `Command(SkinBrowser)` |
| `Ctrl+T` | `ToggleTimeMode` |
| `Ctrl+A` | `Command(AlwaysOnTop)` |
| `Ctrl+D` | `Command(DoubleSize)` |
| `Ctrl+E` | `Command(EasyMove)` |
| `R` | `Command(Repeat)` |
| `S` | `Command(Shuffle)` |
| `Z` | `Command(Previous)` |
| `X` | `Command(PlayItem)` |
| `C` | `Command(Pause)` |
| `V` | `Command(Stop)` |
| `B` | `Command(Next)` |
| `Left` | `Command(BackFiveSeconds)` |
| `Right` | `Command(ForwardFiveSeconds)` |
| `Ctrl+Z` | `Command(StartOfList)` |
| `Ctrl+B` | `Command(EndOfList)` |
| `Numpad1` | `Command(TenTracksBack)` |
| `Numpad3` | `Command(TenTracksForward)` |
| `Ctrl+Shift+K` | `Command(StartStopPlugIn)` |

`Z`, `X`, `C`, `V`, `B`, `R` and `S` are the bindings the host already had; they move into the table so the hint and the binding live in one place.

- [ ] **Step 7: Write the remaining tests**

Add to `crates/wa-ui/tests/menu.rs`:

```rust
#[test]
fn the_unsupported_leaves_are_disabled() {
    let items = main_menu(&context());
    let about = items.first().expect("the first entry");
    assert!(matches!(about, MenuItem::Command(MenuCommand::About)));
    assert_eq!(MenuCommand::About.state(&context()), MenuState::Disabled);
    assert_eq!(MenuCommand::Exit.state(&context()), MenuState::Enabled);
}

#[test]
fn the_state_follows_the_application() {
    let mut context = context();
    assert_eq!(MenuCommand::Shuffle.state(&context), MenuState::Enabled);
    context.shuffle = true;
    assert_eq!(MenuCommand::Shuffle.state(&context), MenuState::Checked);

    context.repeat = RepeatMode::All;
    assert_eq!(MenuCommand::Repeat.state(&context), MenuState::Checked);

    context.time_mode = TimeMode::Remaining;
    assert_eq!(MenuCommand::TimeRemaining.state(&context), MenuState::Checked);
    assert_eq!(MenuCommand::TimeElapsed.state(&context), MenuState::Enabled);
}

#[test]
fn a_disabled_leaf_has_no_outcome() {
    assert!(menu_outcome(MenuCommand::About, &context()).is_none());
    assert!(menu_outcome(MenuCommand::Exit, &context()).is_some());
}
```

Add the tree's submenu tests: the `Play` submenu holds `File`, `Url`, `Folder`, a separator and the `Bookmark` submenu; the `Options` submenu holds `Preferences`, the `Skins` submenu, a separator, `TimeElapsed`, `TimeRemaining`, a separator, `AlwaysOnTop`, `DoubleSize`, `EasyMove`, a separator, `Repeat` and `Shuffle`; the `Playback` submenu holds the fifteen transport and jump entries in the original's order.

- [ ] **Step 8: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 9: Commit**

```
subject: Port the original's main menu into a model
body: The command tree, the labels, the accelerators, the states and the outcomes, taken leaf by leaf from the original's Winamp.rc.
```

---

### Task 4: The menu layout and drawing

**Files:**
- Modify: `crates/wa-ui/src/menu.rs`
- Test: `crates/wa-ui/tests/menu.rs`

**Interfaces:**
- Consumes: Task 3's types; `wa_ui::canvas::{Canvas, Rect}`; `wa_ui::skin::Skin`; `wa_ui::widgets::text_width`.
- Produces:
  - `pub struct MenuMetrics { pub border: i32, pub item_height: i32, pub separator_height: i32, pub padding: i32, pub check_width: i32, pub arrow_width: i32, pub min_width: i32 }` with `MenuMetrics::default()` = `{ border: 1, item_height: 11, separator_height: 3, padding: 3, check_width: 7, arrow_width: 5, min_width: 60 }`.
  - `pub struct MenuLayout { pub width: i32, pub height: i32, pub items: Vec<Rect>, pub arrows: Vec<Rect> }`
  - `pub fn layout_menu(items: &[MenuItem], metrics: &MenuMetrics) -> MenuLayout`
  - `pub fn hit_test_menu(layout: &MenuLayout, x: i32, y: i32) -> Option<usize>`
  - `pub fn draw_menu(canvas: &mut impl Canvas, items: &[MenuItem], layout: &MenuLayout, context: &MenuContext, hovered: Option<usize>, skin: &Skin)`

- [ ] **Step 1: Write the failing test**

Add to `crates/wa-ui/tests/menu.rs`:

```rust
use wa_ui::menu::{MenuMetrics, layout_menu, hit_test_menu};

#[test]
fn the_menu_is_as_wide_as_its_longest_label() {
    let items = main_menu(&context());
    let layout = layout_menu(&items, &MenuMetrics::default());

    let longest = items
        .iter()
        .filter_map(|item| match item {
            MenuItem::Command(command) => Some(command.label().key()),
            MenuItem::Submenu { command, .. } => Some(command.label().key()),
            MenuItem::Separator => None,
        })
        .map(|key| wa_ui::widgets::text_width(key).max(0))
        .max()
        .expect("a label");

    assert!(layout.width >= longest);
    assert_eq!(layout.width, layout.width.max(MenuMetrics::default().min_width));
}

#[test]
fn a_click_finds_the_item_under_it() {
    let items = main_menu(&context());
    let layout = layout_menu(&items, &MenuMetrics::default());

    assert_eq!(hit_test_menu(&layout, 0, 0), None);
    let first = layout.items.first().expect("the first item");
    assert_eq!(
        hit_test_menu(&layout, first.x + 1, first.y + 1),
        Some(0)
    );
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test menu`
Expected: FAIL — `MenuMetrics` and `layout_menu` do not exist.

- [ ] **Step 3: Implement the layout**

`layout_menu` computes:

- the content width = the widest label plus its accelerator text, plus the check column, the arrow column and the padding; the menu's width is `max(min_width, content + 2 * border)`;
- each item's rectangle is `(border + padding, y, content_width, item_height)` where `y` starts at `border` and grows by `item_height` for an item and by `separator_height` for a separator;
- a separator's rectangle has the separator's height and no label;
- the arrow column holds a 5 px wide rectangle at the right edge of each submenu item;
- the menu's height is the last item's bottom plus `border`.

The label's width is `text_width(&current(label))`; the accelerator's width is `text_width(accelerator_text)`. The label and the accelerator share one row: the label at the left of the content area, the accelerator right-aligned in the content area.

- [ ] **Step 4: Implement the hit test**

`hit_test_menu` returns the index of the item whose rectangle contains the point, and `None` for a point outside the menu or on a separator.

- [ ] **Step 5: Implement the drawing**

`draw_menu` draws, in order:

1. the background: `skin.panel` over the whole menu;
2. the border: `skin.background` one pixel around the menu;
3. the separators: `skin.background` lines between the items;
4. the labels: `skin.text` for an enabled item, `skin.dim_text` for a disabled one;
5. the accelerators: `skin.dim_text`, right-aligned;
6. the check mark `✓` for a checked item, at the left of the check column — the built-in font has no `✓`, so draw a 3×3 filled square in `skin.text` instead;
7. the submenu arrow: a 3×3 triangle in `skin.text` at the arrow's centre;
8. the hovered item: `skin.button_active` behind the label and `skin.button_text` for the label.

- [ ] **Step 6: Write the drawing test**

Add to `crates/wa-ui/tests/menu.rs`:

```rust
use wa_ui::{Skin, SoftwareCanvas};

#[test]
fn the_hovered_item_is_highlighted() {
    let items = main_menu(&context());
    let layout = layout_menu(&items, &MenuMetrics::default());
    let mut canvas = SoftwareCanvas::new(
        u32::try_from(layout.width).expect("width"),
        u32::try_from(layout.height).expect("height"),
    );

    draw_menu(&mut canvas, &items, &layout, &context(), Some(0), Skin::builtin());

    let hovered = layout.items[0];
    let pixel = canvas
        .pixel(
            u32::try_from(hovered.x).expect("x"),
            u32::try_from(hovered.y).expect("y"),
        )
        .expect("a pixel");
    assert_eq!(pixel, Skin::builtin().button_active);
}
```

- [ ] **Step 7: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 8: Commit**

```
subject: Lay out and draw the main menu
body: The metrics, the item rectangles, the hit test and the drawing, in the built-in palette.
```

---

### Task 5: The title bar buttons

**Files:**
- Modify: `crates/wa-ui/src/model.rs` (`HitTarget`)
- Modify: `crates/wa-ui/src/active.rs` (`TitleBarArt`, `title_bar_art`)
- Modify: `crates/wa-ui/src/windows/main.rs` (`MainLayout`, `main_hit_test`, `main_action`, the title bar drawing)
- Modify: `crates/wa-ui/src/lib.rs` (re-export `TitleBarArt`)
- Modify: `crates/wa-ui/tests/main_window.rs`
- Modify: `crates/wa-ui/tests/classic_render.rs` (use the shared `support` module)
- Create: `crates/wa-ui/tests/support/mod.rs`
- Modify: `crates/wa-ui/tests/reference/windows.png` (regenerated)

**Interfaces:**
- Consumes: `wa_ui::canvas::{Canvas, Rect}`; `wa_skin::FontKind` is not needed here.
- Produces:
  - `HitTarget::MenuButton`, `HitTarget::MinimizeButton`, `HitTarget::ShadeButton`, `HitTarget::CloseButton`.
  - `MainLayout` gains `pub menu_button: Rect` (6, 3, 9, 9), `pub minimize_button: Rect` (244, 3, 9, 9), `pub shade_button: Rect` (254, 3, 9, 9), `pub close_button: Rect` (264, 3, 9, 9).
  - `pub struct TitleBarArt { pub icon: Sprite, pub icon_pressed: Sprite, pub minimize: Sprite, pub minimize_pressed: Sprite, pub shade: Sprite, pub shade_pressed: Sprite, pub shade_shaded: Sprite, pub shade_shaded_pressed: Sprite, pub close: Sprite, pub close_pressed: Sprite }`
  - `ActiveSkin::title_bar_art(&self) -> Option<TitleBarArt>`
  - `ActiveSkin::title_bar_strip(&self, active: bool, shaded: bool) -> Option<Sprite>` — the 275×14 strip at `titlebar.bmp` (27, l).

- [ ] **Step 1: Write the failing test**

Add to `crates/wa-ui/tests/main_window.rs`:

```rust
#[test]
fn the_title_bar_buttons_are_at_the_classic_positions() {
    let skin = Skin::builtin();

    assert_eq!(
        main_hit_test(6, 3, skin),
        Some(HitTarget::MenuButton)
    );
    assert_eq!(
        main_hit_test(244, 3, skin),
        Some(HitTarget::MinimizeButton)
    );
    assert_eq!(
        main_hit_test(254, 3, skin),
        Some(HitTarget::ShadeButton)
    );
    assert_eq!(
        main_hit_test(264, 3, skin),
        Some(HitTarget::CloseButton)
    );
}

#[test]
fn the_buttons_win_over_the_title_bar() {
    let skin = Skin::builtin();
    assert_eq!(main_hit_test(20, 3, skin), Some(HitTarget::TitleBar));
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test main_window the_title_bar_buttons`
Expected: FAIL — the `HitTarget` variants do not exist.

- [ ] **Step 3: Add the hit targets and the rectangles**

In `crates/wa-ui/src/model.rs`, add to `HitTarget`:

```rust
    /// The menu button in the title bar's top-left corner.
    MenuButton,
    /// The minimize button in the title bar's top-right corner.
    MinimizeButton,
    /// The shade button in the title bar's top-right corner.
    ShadeButton,
    /// The close button in the title bar's top-right corner.
    CloseButton,
```

In `crates/wa-ui/src/windows/main.rs`, add the four rectangles to `MainLayout` and to `main_layout`:

```rust
        menu_button: Rect::new(6, 3, 9, 9),
        minimize_button: Rect::new(244, 3, 9, 9),
        shade_button: Rect::new(254, 3, 9, 9),
        close_button: Rect::new(264, 3, 9, 9),
```

In `main_hit_test`, test the four rectangles **before** the title bar, so the buttons win over the drag handle. In `main_action`, the four new targets produce `None` (the host handles them).

- [ ] **Step 4: Add the art lookup**

In `crates/wa-ui/src/active.rs`:

```rust
/// The classic title bar button art, when the skin has it.
#[derive(Debug, Clone, PartialEq)]
pub struct TitleBarArt {
    /// The app-icon button, drawn as the menu button.
    pub icon: Sprite,
    /// The app-icon button, pressed.
    pub icon_pressed: Sprite,
    /// The minimize button.
    pub minimize: Sprite,
    /// The minimize button, pressed.
    pub minimize_pressed: Sprite,
    /// The shade button.
    pub shade: Sprite,
    /// The shade button, pressed.
    pub shade_pressed: Sprite,
    /// The shade button, in shade mode.
    pub shade_shaded: Sprite,
    /// The shade button, in shade mode, pressed.
    pub shade_shaded_pressed: Sprite,
    /// The close button.
    pub close: Sprite,
    /// The close button, pressed.
    pub close_pressed: Sprite,
}
```

`ActiveSkin::title_bar_art()` returns `None` unless the skin's `titlebar.bmp` is at least 302 wide and 44 high (the shade strip is at row 42 and the mini slider's art at row 36); otherwise it cuts the ten sprites:

| Sprite | Source rectangle in `titlebar.bmp` |
| --- | --- |
| `icon` | (0, 0) 9×9 |
| `icon_pressed` | (0, 9) 9×9 |
| `minimize` | (9, 0) 9×9 |
| `minimize_pressed` | (9, 9) 9×9 |
| `shade` | (0, 18) 9×9 |
| `shade_pressed` | (9, 18) 9×9 |
| `shade_shaded` | (0, 27) 9×9 |
| `shade_shaded_pressed` | (9, 27) 9×9 |
| `close` | (18, 0) 9×9 |
| `close_pressed` | (18, 9) 9×9 |

`ActiveSkin::title_bar_strip(active, shaded)` returns the 275×14 strip at `titlebar.bmp` (27, l), where `l` is 0 (active), 15 (inactive), 29 (shade mode, active) or 42 (shade mode, inactive) — and `None` when the skin has no such strip.

- [ ] **Step 5: Draw the title bar**

In `draw_main` (`crates/wa-ui/src/windows/main.rs`), replace the current whole-bitmap `titlebar.bmp` blit with:

1. `skin.title_bar_strip(active, shaded)` — when it is `Some`, blit it over the title bar; when it is `None` and the skin has a `titlebar.bmp` of exactly 275×14, blit that (the Winamp 5 default skin's bar); when there is none, fill the title bar with `skin.palette.title_bar` and draw the centred title, as today.
2. The four buttons: with `skin.title_bar_art()`, blit the four sprites at the four rectangles; without it, draw them with the palette — the menu button as a filled square (`skin.palette.button`), minimize as `_`, shade as `▲` and close as `X` (`skin.palette.button_text`), each centred in its 9×9 rectangle.

`draw_main` needs to know whether the window is active and whether it is shaded. Change its signature to `fn draw_main(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin, active: bool, shaded: bool)` and `render_main` to `pub fn render_main(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin, scale: u32, active: bool, shaded: bool)`.

Every caller of `render_main` passes `true` for `active` and `false` for `shaded` until Task 8 changes the host:

- `crates/wa-ui/src/host.rs` (`draw_window`, `draw_window_gpu`)
- `crates/wa-ui/src/snapshot.rs`
- `crates/wa-ui/tests/main_window.rs`, `crates/wa-ui/tests/classic_render.rs`, `crates/wa-ui/tests/snapshots.rs`

- [ ] **Step 6: Write the art-rule test**

Move `bmp24` and `make_zip` from `crates/wa-ui/tests/classic_render.rs` into `crates/wa-ui/tests/support/mod.rs`:

```rust
//! Shared helpers for the interface tests.

#![allow(missing_docs)]

/// A 24-bit BMP of `width` × `height`, with a pixel function.
pub fn bmp24(width: u32, height: u32, pixel: impl Fn(u32, u32) -> (u8, u8, u8)) -> Vec<u8> { … }

/// A zip archive with the given entries.
pub fn make_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> { … }
```

`crates/wa-ui/tests/classic_render.rs` then uses `mod support;` and `support::bmp24` / `support::make_zip`.

In `crates/wa-ui/tests/main_window.rs`, add:

```rust
mod support;

#[test]
fn a_classic_skin_has_the_title_bar_button_art() {
    let bytes = support::make_zip(&[(
        "titlebar.bmp".to_owned(),
        support::bmp24(344, 87, |_, _| (10, 20, 30)),
    )]);
    let skin = wa_skin::load(&bytes).expect("a classic skin");
    let active = ActiveSkin::from_skin(skin);

    assert!(active.title_bar_art().is_some());
    assert!(active.title_bar_strip(true, false).is_some());
}

#[test]
fn a_modern_skin_has_no_title_bar_button_art() {
    let skin = ActiveSkin::builtin();
    assert!(skin.title_bar_art().is_none());
    assert!(skin.title_bar_strip(true, false).is_none());
}
```

- [ ] **Step 7: Regenerate the reference image**

The main window's pixels changed, so the reference image must be regenerated:

```bash
rm crates/wa-ui/tests/reference/windows.png
cargo test -p wa-ui --test snapshots   # writes the new reference and fails once
cargo test -p wa-ui --test snapshots   # passes against the new reference
```

Commit the regenerated `crates/wa-ui/tests/reference/windows.png` with this task.

- [ ] **Step 8: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 9: Commit**

```
subject: Draw the main window's title bar buttons
body: The four classic buttons at their classic positions, cut from the skin's titlebar.bmp, with a palette fallback for skins without the classic art.
```

---

### Task 6: The shaded main window

**Files:**
- Modify: `crates/wa-ui/src/windows/main.rs`
- Modify: `crates/wa-ui/src/lib.rs` (re-export the shade layout)
- Test: `crates/wa-ui/tests/main_window.rs`

**Interfaces:**
- Consumes: Task 5's `HitTarget` variants and `ActiveSkin::title_bar_strip`.
- Produces:
  - `pub const SHADE_WINDOW_SIZE: (u32, u32) = (275, 14);`
  - `pub struct ShadeLayout { pub title_bar: Rect, pub clock: Rect, pub analyser: Rect, pub buttons: [(TransportButton, Rect); 6], pub position: Rect, pub shade_button: Rect, pub close_button: Rect }`
  - `pub fn shade_layout() -> ShadeLayout`
  - `pub fn main_shade_hit_test(x: i32, y: i32) -> Option<HitTarget>`
  - `pub fn main_shade_action(target: HitTarget, x: i32) -> Option<UiAction>`
  - `pub fn render_main_shaded(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin, scale: u32, active: bool)`

- [ ] **Step 1: Write the failing test**

Add to `crates/wa-ui/tests/main_window.rs`:

```rust
#[test]
fn the_shade_bar_has_the_classic_geometry() {
    let layout = shade_layout();

    assert_eq!(layout.clock, Rect::new(126, 4, 40, 6));
    assert_eq!(layout.analyser, Rect::new(78, 4, 39, 8));
    assert_eq!(layout.position, Rect::new(226, 4, 17, 7));
    assert_eq!(layout.shade_button, Rect::new(254, 3, 9, 9));
    assert_eq!(layout.close_button, Rect::new(264, 3, 9, 9));
}

#[test]
fn the_shade_bar_has_six_transport_buttons() {
    let layout = shade_layout();
    let buttons: Vec<Rect> = layout.buttons.iter().map(|(_, rect)| *rect).collect();

    assert_eq!(buttons[0], Rect::new(168, 2, 8, 10));
    assert_eq!(buttons[1], Rect::new(176, 2, 10, 10));
    assert_eq!(buttons[2], Rect::new(186, 2, 9, 10));
    assert_eq!(buttons[3], Rect::new(195, 2, 9, 10));
    assert_eq!(buttons[4], Rect::new(204, 2, 11, 10));
    assert_eq!(buttons[5], Rect::new(215, 2, 10, 10));
}

#[test]
fn the_shade_bar_buttons_are_clickable() {
    assert_eq!(
        main_shade_hit_test(170, 5),
        Some(HitTarget::Button(TransportButton::Previous))
    );
    assert_eq!(
        main_shade_hit_test(180, 5),
        Some(HitTarget::Button(TransportButton::Play))
    );
    assert_eq!(
        main_shade_hit_test(230, 5),
        Some(HitTarget::PositionBar)
    );
    assert_eq!(main_shade_hit_test(256, 5), Some(HitTarget::ShadeButton));
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test main_window the_shade_bar`
Expected: FAIL — `shade_layout` does not exist.

- [ ] **Step 3: Implement the shade layout and the hit test**

The layout's rectangles come from the original's windowshade bar (`../winamp/Src/Winamp/Ui.cpp:205` and `draw_main.cpp:452`):

- the clock at (126, 4) 40×6;
- the analyser box at (78, 4) 39×8 (the original's `inreg(78,4,116,11)`);
- the six transport buttons, from the original's boundaries at x = 176, 186, 195, 204 and 215: previous (168, 2, 8, 10), play (176, 2, 10, 10), pause (186, 2, 9, 10), stop (195, 2, 9, 10), next (204, 2, 11, 10) and eject (215, 2, 10, 10);
- the mini position slider at (226, 4) 17×7;
- the shade button at (254, 3) 9×9 and the close button at (264, 3) 9×9.

`main_shade_hit_test` returns `HitTarget::Button(TransportButton::…)` for the six buttons, `HitTarget::PositionBar` for the slider, `HitTarget::ShadeButton` and `HitTarget::CloseButton` for the two title bar buttons, and `None` elsewhere.

`main_shade_action` maps them: the six buttons to `Previous`, `Play`, `Pause`, `Stop`, `Next` and `OpenFiles`; the slider to `UiAction::Seek(fraction_at(layout.position, x))`; the shade and close buttons to `None` (the host handles them).

- [ ] **Step 4: Implement the drawing**

`render_main_shaded` draws, at logical scale:

1. the shade strip: `skin.title_bar_strip(active, true)` — the strip at row 29 (active) or 42 (inactive); without a classic strip, fill the title bar with `skin.palette.title_bar`;
2. the shade and close buttons, from `skin.title_bar_art()`'s `shade_shaded` / `shade_shaded_pressed` and `close` / `close_pressed`, or the palette fallback;
3. the clock: the time as `MM:SS`, or `-MM:SS` in the remaining mode, drawn with the skin's 5×6 text font (`ActiveSkin::sprite_font(FontKind::Text)`) through `crate::sprite_font::draw_sprite_text` at (130, 4); without a text font, `canvas.draw_text(130, 4, …, skin.palette.panel_text, 1)`;
4. the analyser: the model's bands drawn small inside `layout.analyser`, with `draw_visualizer_bands`;
5. the mini transport buttons: the strip's own art carries them, so nothing is drawn over them; without the classic art, the palette fallback draws the six labels;
6. the mini position slider: the track from `titlebar.bmp` (0, 36) 17×7 and the 3 px knob at (17 + a*3, 36), where `a` is 0 when the position is below 6/13, 1 below 9/13 and 2 above, and the position is `op = (position * 12) / 256` clamped to 1..=13, as the original does. Without the classic art, draw the track with `skin.palette.slider_track` and the knob with `skin.palette.slider_knob`.

- [ ] **Step 5: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 6: Commit**

```
subject: Draw the classic windowshade bar
body: The 275x14 shade bar with its clock, analyser, six mini transport buttons and mini position slider.
```

---

### Task 7: The menu popup

The host opens a borderless window per menu level and routes its input back to the model.

**Files:**
- Modify: `crates/wa-ui/src/host.rs`
- Modify: `crates/wa-ui/src/lib.rs` (re-export the new public host helpers)
- Test: `crates/wa-ui/tests/host_logic.rs`

**Interfaces:**
- Consumes: Task 3's `main_menu`, `menu_outcome`, `MenuItem`, `MenuContext`, `HostCommand`; Task 4's `layout_menu`, `hit_test_menu`, `draw_menu`, `MenuMetrics`.
- Produces (in `host.rs`, `pub` so the tests can reach them):
  - `pub fn menu_popup_position(origin: (i32, i32), size: (i32, i32), screen: (i32, i32)) -> (i32, i32)` — the popup's top-left in physical pixels, clamped to the screen.
  - `pub fn popup_target(popups: &[MenuPopupRect], point: (i32, i32)) -> Option<usize>` — the index of the popup containing the point, the deepest one first.
  - `pub struct MenuPopupRect { pub x: i32, pub y: i32, pub width: i32, pub height: i32 }`
  - `pub fn menu_should_open(is_open: bool) -> bool` — the menu button toggles: `!is_open`.
  - `pub fn clamped_index(current: usize, length: usize, offset: i32) -> Option<usize>` — the playlist index an offset reaches, clamped into the playlist.
  - The host gains the fields `always_on_top: bool` (initialised from `options.always_on_top`), `double_size: bool` and `easy_move: bool` (both `false`), and the methods `perform(outcome: MenuOutcome)` and `set_always_on_top(on: bool)`, `set_double_size(on: bool)`, `set_easy_move(on: bool)`.

  `perform` handles **every** `HostCommand` variant — the host's own outcomes belong to this task, so the match is exhaustive and no variant is left unhandled:

  | `HostCommand` | What the host does |
  | --- | --- |
  | `OpenFilesAndPlay` | open the file dialog, add the chosen files and play the first one |
  | `OpenSkinDialog` | open a file dialog for a `.wsz` and load the skin |
  | `LoadBuiltinSkin` | load the embedded default skin (`wa_skin::embedded_default`) |
  | `SetAlwaysOnTop(on)` | store the flag and set the window level on every window |
  | `SetDoubleSize(on)` | store the flag and re-lay out the windows |
  | `SetEasyMove(on)` | store the flag |
  | `ToggleWindow(kind)` | `toggle_window_visible(kind)` |
  | `SeekRelative(seconds)` | `seek_relative(seconds)` |
  | `PlayOffset(delta)` | play the entry `delta` positions away, clamped by `clamped_index` |
  | `PlayFirst` | play the first playlist entry |
  | `PlayLast` | play the last playlist entry |
  | `Quit` | `event_loop.exit()` |

  `MenuOutcome::Action(action)` goes to `self.app.handle_action(action)`.

  `set_double_size` re-lays out the windows: take the main window's current physical position, divide it by the display scale to get the layout origin, compute `docked_layout(origin, self.layout_scale())`, and request each window's new inner size and outer position (the physical size is the layout size times the display scale, as `create_windows` does). The scale becomes:

  ```rust
      /// The layout scale: the user's zoom, doubled when the double size option is on.
      fn layout_scale(&self) -> u32 {
          self.user_scale() * if self.double_size { 2 } else { 1 }
      }

      /// The total zoom: the layout scale times the display's scale factor.
      fn logical_scale(&self) -> u32 {
          self.layout_scale() * self.display_scale
      }
  ```

  `create_windows` uses `docked_layout((0, 0), self.layout_scale())` instead of `self.user_scale()`.

- [ ] **Step 1: Write the failing test**

Add to `crates/wa-ui/tests/host_logic.rs`:

```rust
#[test]
fn a_menu_near_the_edge_stays_on_the_screen() {
    // The menu is 100 wide and 200 high on a 800x600 screen.
    assert_eq!(menu_popup_position((750, 500), (100, 200), (800, 600)), (700, 400));
    assert_eq!(menu_popup_position((10, 10), (100, 200), (800, 600)), (10, 10));
}

#[test]
fn the_deepest_popup_under_the_point_wins() {
    let popups = vec![
        MenuPopupRect { x: 0, y: 0, width: 100, height: 100 },
        MenuPopupRect { x: 100, y: 0, width: 80, height: 60 },
    ];
    assert_eq!(popup_target(&popups, (110, 10)), Some(1));
    assert_eq!(popup_target(&popups, (10, 10)), Some(0));
    assert_eq!(popup_target(&popups, (500, 500)), None);
}

#[test]
fn the_menu_button_toggles_the_menu() {
    assert!(menu_should_open(false));
    assert!(!menu_should_open(true));
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test host_logic`
Expected: FAIL — the functions do not exist.

- [ ] **Step 3: Implement the pure helpers**

In `crates/wa-ui/src/host.rs`:

```rust
/// The top-left of a popup of `size` at `origin`, clamped to the `screen`.
///
/// The screen size is the monitor's size in physical pixels; a popup that would
/// hang off the right or the bottom edge is moved back onto it.
#[must_use]
pub fn menu_popup_position(origin: (i32, i32), size: (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let x = origin.0.clamp(0, (screen.0 - size.0).max(0));
    let y = origin.1.clamp(0, (screen.1 - size.1).max(0));
    (x, y)
}

/// The rectangle of an open menu popup, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuPopupRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

/// The index of the popup under `point`, the deepest one first.
#[must_use]
pub fn popup_target(popups: &[MenuPopupRect], point: (i32, i32)) -> Option<usize> {
    popups
        .iter()
        .enumerate()
        .rev()
        .find(|(_, rect)| {
            point.0 >= rect.x
                && point.0 < rect.x + rect.width
                && point.1 >= rect.y
                && point.1 < rect.y + rect.height
        })
        .map(|(index, _)| index)
}

/// Whether clicking the menu button should open the menu.
#[must_use]
pub fn menu_should_open(is_open: bool) -> bool {
    !is_open
}
```

- [ ] **Step 4: Implement the popup windows**

In `crates/wa-ui/src/host.rs`, add:

```rust
/// One open menu level.
struct MenuPopup {
    /// The popup's window.
    window: Window,
    /// The popup's surface.
    surface: Surface<OwnedDisplayHandle, OwnedWindowHandle>,
    /// The items of this level.
    items: Vec<MenuItem>,
    /// The item indices from the root to this level.
    path: Vec<usize>,
    /// The highlighted item of this level.
    hovered: Option<usize>,
    /// The level this popup shows.
    kind: MenuLevel,
}

/// What a menu popup shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuLevel {
    /// The root menu.
    Root,
    /// The submenu of the item at this index of the parent level.
    Submenu { parent: usize },
}
```

The host gains the field `menu: Vec<MenuPopup>` and the methods:

- `fn menu_context(&self) -> MenuContext` — builds the context from the app's model and the host's own flags;
- `fn open_menu(&mut self, event_loop: &ActiveEventLoop)` — builds the tree, lays it out and creates the root popup;
- `fn open_submenu(&mut self, event_loop: &ActiveEventLoop, level: usize, index: usize)` — creates the popup for the submenu of the item at `index` of the level `level`;
- `fn close_menu(&mut self)` — drops every popup;
- `fn perform(&mut self, outcome: MenuOutcome)` — carries out an outcome; the table above says what each `HostCommand` does;
- `fn draw_menu_popup(&mut self, index: usize)` — draws the popup's menu into its surface.

The root popup's window is created with:

```rust
        let attributes = Window::default_attributes()
            .with_title("rustamp")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(winit::dpi::PhysicalSize::new(width, height))
            .with_position(winit::dpi::PhysicalPosition::new(x, y))
            .with_active(true);
```

where `width` and `height` are the menu's logical size times `logical_scale()`, and `x`/`y` come from `menu_popup_position`.

The popup's origin is the main window's outer position plus the menu button's bottom-left corner, in physical pixels: the main window's `outer_position()` plus `(6 * scale, 12 * scale)`, where `scale` is `logical_scale()`. The screen size for the clamp comes from the main window's `current_monitor()` size when it is available, and from the main window's inner size otherwise.

The popup needs its own softbuffer `Context`, because the one `create_windows` builds is dropped when it returns. Build it from the main window's display handle:

```rust
        let display_handle = OwnedDisplayHandle(
            self.windows
                .first()
                .expect("a window")
                .window
                .display_handle()
                .expect("a display handle")
                .as_raw(),
        );
        let context = Context::new(display_handle).expect("a softbuffer context");
        let mut surface = Surface::new(&context, OwnedWindowHandle(window.window_handle().expect("a window handle").as_raw()))
            .expect("a surface");
```

Submenu popups are created without `.with_active(true)`, so the pointer can move from the root into the submenu without the root losing the focus.

- [ ] **Step 5: Route the input**

In `Host::window_event`:

- a `WindowEvent::Focused(false)` on a popup closes every menu;
- a `WindowEvent::CursorMoved` on a popup updates the hovered item, and opens the submenu when the pointer enters an item that has one;
- a `WindowEvent::MouseInput` with the left button pressed on a popup hits the menu at the pointer's position: a leaf performs its outcome and closes every menu; an item with a submenu opens the submenu; a separator does nothing;
- a `WindowEvent::KeyboardInput` on a popup handles `Escape` (close every menu), `Up`/`Down` (move the highlight) and `Enter` (perform the highlighted leaf);
- a click in a window that is not a popup, while a menu is open, closes every menu and **consumes** the click, so it does not also press the widget underneath.

The main window's mouse handler gains the menu button: a click on `HitTarget::MenuButton` calls `menu_should_open(!self.menu.is_empty())` and either opens or closes the menu, and returns without pressing anything else.

The popup's pointer position is converted to the popup's logical pixels the same way the other windows' positions are: divide by the display scale and by the user scale.

- [ ] **Step 6: Draw the popup**

`draw_menu_popup` creates a `SoftwareCanvas` of the popup's physical size, wraps it in `ScaledCanvas::new(&mut canvas, scale)`, draws the menu with `draw_menu`, and presents it through the popup's surface, in the same `0xAABBGGRR` order the other windows use.

- [ ] **Step 7: Write the playlist-offset test**

Add to `crates/wa-ui/tests/host_logic.rs`:

```rust
#[test]
fn a_playlist_offset_is_clamped_to_the_playlist() {
    assert_eq!(clamped_index(0, 1, -10), Some(0));
    assert_eq!(clamped_index(2, 5, -10), Some(0));
    assert_eq!(clamped_index(2, 5, 10), Some(4));
    assert_eq!(clamped_index(2, 5, 1), Some(3));
    assert_eq!(clamped_index(0, 0, 1), None);
}
```

with, in `crates/wa-ui/src/host.rs`:

```rust
/// The playlist index an offset reaches, clamped into the playlist.
///
/// `current` is the index of the playing entry, `length` the playlist's length and
/// `offset` the number of entries to move. A playlist with no entries has no index.
#[must_use]
pub fn clamped_index(current: usize, length: usize, offset: i32) -> Option<usize> {
    if length == 0 {
        return None;
    }
    let target = i64::try_from(current).unwrap_or(0) + i64::from(offset);
    let target = target.clamp(0, i64::try_from(length - 1).unwrap_or(0));
    usize::try_from(target).ok()
}
```

- [ ] **Step 8: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 8: Commit**

```
subject: Open the main menu in a popup window
body: One borderless window per menu level, with the classic's submenus flying out to the right.
```

---

### Task 8: The title bar actions and the accelerators

**Files:**
- Modify: `crates/wa-ui/src/host.rs`
- Modify: `crates/wa-ui/src/lib.rs` (re-export `binding_for` and `clamped_index`)
- Test: `crates/wa-ui/tests/host_logic.rs`

**Interfaces:**
- Consumes: Task 3's `BINDINGS`, `MenuBindingAction`, `MenuCommand`, `HostCommand`; Task 5's `HitTarget` variants; Task 6's `main_shade_hit_test`, `main_shade_action`, `render_main_shaded`.
- Produces:
  - `Host` gains the fields `always_on_top: bool`, `double_size: bool`, `easy_move: bool`.
  - `pub fn binding_for(key: &Key, modifiers: ModifiersState) -> Option<MenuBindingAction>` — the host's key lookup, over `BINDINGS`.

- [ ] **Step 1: Write the failing test**

Add to `crates/wa-ui/tests/host_logic.rs`:

```rust
#[test]
fn the_bindings_cover_the_originals_shortcuts() {
    use winit::keyboard::{Key, ModifiersState};

    let cases = [
        ("l", ModifiersState::empty(), MenuBindingAction::Command(MenuCommand::File)),
        ("a", ModifiersState::CONTROL, MenuBindingAction::Command(MenuCommand::AlwaysOnTop)),
        ("t", ModifiersState::CONTROL, MenuBindingAction::ToggleTimeMode),
        ("z", ModifiersState::empty(), MenuBindingAction::Command(MenuCommand::Previous)),
    ];

    for (character, modifiers, expected) in cases {
        let key = Key::Character(character.to_owned());
        assert_eq!(binding_for(&key, modifiers), Some(expected));
    }
}

#[test]
fn a_disabled_shortcut_is_not_bound() {
    use winit::keyboard::{Key, ModifiersState};

    // Ctrl+L is the URL entry, which rustamp cannot perform, so it is free.
    let key = Key::Character("l".to_owned());
    assert_eq!(binding_for(&key, ModifiersState::CONTROL), None);
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-ui --test host_logic the_bindings`
Expected: FAIL — `binding_for` does not exist.

- [ ] **Step 3: Implement the key lookup**

In `crates/wa-ui/src/host.rs`:

```rust
/// The menu binding a key combination performs, if any.
#[must_use]
pub fn binding_for(key: &Key, modifiers: ModifiersState) -> Option<MenuBindingAction> {
    BINDINGS
        .iter()
        .find(|binding| binding.matches(key, modifiers))
        .map(|binding| binding.action)
}
```

`binding_matches` compares the modifiers exactly (control, shift and alt must all agree) and the key:

- `MenuKey::Character(c)` matches `Key::Character(pressed)` when the pressed character equals `c` ignoring ASCII case;
- `MenuKey::Left` matches `Key::Named(NamedKey::ArrowLeft)`;
- `MenuKey::Right` matches `Key::Named(NamedKey::ArrowRight)`;
- `MenuKey::Numpad1` matches `Key::Named(NamedKey::Numpad1)`;
- `MenuKey::Numpad3` matches `Key::Named(NamedKey::Numpad3)`.

`binding_matches` lives in `crates/wa-ui/src/host.rs`, next to `binding_for`: the menu module stays free of winit, and the table and the matcher stay together.

- [ ] **Step 4: Replace the host's key handling**

In `Host::handle_keyboard`, replace the character match (`z`, `x`, `c`, `v`, `b`, `s`, `r`) with the table:

```rust
        if let Some(action) = binding_for(&event.logical_key, self.modifiers) {
            self.perform_binding(action);
            return;
        }
```

`perform_binding` carries out the binding:

- `Command(command)` → `menu_outcome(command, &self.menu_context())`, then `perform(outcome)`;
- `ToggleTimeMode` → `self.app.handle_action(UiAction::ToggleTimeMode)`.

The arrow keys now seek five seconds, as the menu advertises: change `ArrowLeft`/`ArrowRight` from `seek_relative(-10.0)`/`seek_relative(10.0)` to `seek_relative(-5.0)`/`seek_relative(5.0)`.

The `Ctrl+Shift+S` skin cycling stays as it is; it is not in the original's menu.

- [ ] **Step 5: Implement the title bar buttons**

In `Host::handle_mouse_input`:

- `HitTarget::MenuButton` → open or close the menu (Task 7) and return;
- `HitTarget::MinimizeButton` → `state.window.set_minimized(true)` on the main window, close the menu, and return;
- `HitTarget::ShadeButton` → `toggle_shade(window_id)`, close the menu, and return;
- `HitTarget::CloseButton` → `event_loop.exit()`, and return.

Minimizing or shading the main window closes the menu, so a popup is never left floating over a window that is no longer there.

The mouse handler needs the event loop to create the menu's window, so give it an `&ActiveEventLoop` parameter.

The close button quits the application, as the original's close button does. `Shift` with the close button toggles the main window in the original; rustamp has no tray icon to restore a hidden main window, so the shift-click does nothing.

- [ ] **Step 6: Implement easy move**

Task 7 added the host's `always_on_top`, `double_size` and `easy_move` fields and the `perform` method that carries out every `MenuOutcome`. This step adds the one behaviour those flags still need: **easy move**.

When `easy_move` is on and a click on the main window hits no widget (`hit_test` returns `None`), the window is dragged, as the title bar does today:

```rust
        if self.easy_move && state.kind == WindowKind::Main && target.is_none() {
            let _ = state.window.drag_window();
            return;
        }
```

The drag must not swallow a click on a widget: the check happens only when the hit test found nothing.

- [ ] **Step 7: Wire the shaded window**

The host's `toggle_shade` already resizes the window to the title bar height. Add the rest:

- `draw_window` uses `state.shaded` to choose `render_main_shaded` instead of `render_main`, and passes `active` (whether the window has the focus) to both;
- `hit_test` uses `main_shade_hit_test` for a shaded main window instead of `main_hit_test`;
- `action_for_target` uses `main_shade_action` for a shaded main window;
- the host tracks the focused window: `WindowEvent::Focused(true)` sets it, `Focused(false)` clears it.

The main window's `active` flag is `true` while the menu is open, so the title bar stays highlighted, as the original keeps the owner of a popup highlighted.

- [ ] **Step 8: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 9: Commit**

```
subject: Wire the title bar buttons and the menu shortcuts
body: The menu button, minimize, shade and close, the accelerator table, always on top, double size and easy move.
```

---

## Manual verification

The parts that need a window system are checked by running the application:

```bash
cargo run -p wa-app
```

1. The main window's title bar shows four buttons: the menu button at the top left, and minimize, shade and close at the top right.
2. Clicking the menu button opens the menu below it; the entries are the original's, and the unsupported ones are greyed out.
3. Hovering "Skins" opens its submenu to the right; clicking "Skin Browser..." opens a file dialog.
4. Clicking outside the menu closes it, and the click does not press the widget underneath.
5. The minimize button minimizes the main window; the shade button turns it into the 275×14 bar with the clock, the analyser, the six mini buttons and the mini slider; the close button quits.
6. `L` opens the file dialog; `Alt+E` toggles the playlist; `Ctrl+D` doubles the size; `Ctrl+A` raises the windows; the left and right arrows seek five seconds.
7. With a classic skin (a `.wsz` whose `titlebar.bmp` is 344×87), the buttons are drawn from the skin's art; with the built-in skin, they are drawn with the palette.
