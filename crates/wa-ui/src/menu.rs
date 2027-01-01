//! The main menu, ported from the original Winamp's main menu.
//!
//! The tree mirrors `WINAMP_MAIN` in the original's `Winamp.rc`: the same leaves, in the
//! same order, under the same submenus. A leaf rustamp cannot perform yet is marked
//! unsupported and drawn disabled, the way the original marks unavailable items.
//!
//! The module is pure: no window, no key event, no file. The host turns the tree into
//! windows and matches the key combinations in [`BINDINGS`].

use wa_player::RepeatMode;

use crate::canvas::{Canvas, Color, Rect};
use crate::model::{TimeMode, UiAction, WindowKind};
use crate::skin::Skin;
use crate::strings::{StringId, current};
use crate::widgets::text_width;

/// A command of the main menu.
///
/// Every leaf and every submenu of the original's main menu has one variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuCommand {
    /// About Winamp.
    About,
    /// The play submenu.
    Play,
    /// Play a file.
    File,
    /// Play a URL.
    Url,
    /// Play a folder.
    Folder,
    /// The bookmark submenu.
    Bookmark,
    /// The empty bookmark list.
    NoBookmarks,
    /// Show the file information.
    ViewFileInfo,
    /// The bookmarks submenu.
    Bookmarks,
    /// Edit the bookmarks.
    EditBookmarks,
    /// Bookmark the playing track.
    AddBookmark,
    /// Show the main window.
    MainWindow,
    /// Show the playlist editor.
    PlaylistEditor,
    /// Show the equalizer.
    Equalizer,
    /// Show the video window.
    Video,
    /// The options submenu.
    Options,
    /// Open the preferences.
    Preferences,
    /// The skins submenu.
    Skins,
    /// Open the skin browser.
    SkinBrowser,
    /// Open the skin download page.
    GetMoreSkins,
    /// Load the built-in skin.
    WinampClassic,
    /// Show the elapsed time.
    TimeElapsed,
    /// Show the remaining time.
    TimeRemaining,
    /// Keep the windows above the others.
    AlwaysOnTop,
    /// Draw the windows at twice the size.
    DoubleSize,
    /// Drag the window from its background.
    EasyMove,
    /// Repeat the playlist.
    Repeat,
    /// Shuffle the playlist.
    Shuffle,
    /// The playback submenu.
    Playback,
    /// Play the previous track.
    Previous,
    /// Start playback.
    PlayItem,
    /// Pause playback.
    Pause,
    /// Stop playback.
    Stop,
    /// Play the next track.
    Next,
    /// Stop with a fade-out.
    StopFadeout,
    /// Stop after the current track.
    StopAfterCurrent,
    /// Seek five seconds back.
    BackFiveSeconds,
    /// Seek five seconds forward.
    ForwardFiveSeconds,
    /// Play the first playlist entry.
    StartOfList,
    /// Play the last playlist entry.
    EndOfList,
    /// Play ten playlist entries back.
    TenTracksBack,
    /// Play ten playlist entries forward.
    TenTracksForward,
    /// Jump to a time.
    JumpToTime,
    /// Jump to a file.
    JumpToFile,
    /// The visualisation submenu.
    Visualization,
    /// Show or hide the visualisation window.
    StartStopPlugIn,
    /// Configure the visualisation plug-in.
    ConfigurePlugIn,
    /// Choose the visualisation plug-in.
    SelectPlugIn,
    /// Open the help.
    Help,
    /// Quit the application.
    Exit,
    /// Add files to the playlist.
    PlaylistAddFile,
    /// Add a directory to the playlist.
    PlaylistAddDirectory,
    /// Add a stream to the playlist.
    PlaylistAddUrl,
    /// Remove the selected tracks.
    PlaylistRemoveSelected,
    /// Keep only the selected tracks.
    PlaylistCrop,
    /// Remove every track.
    PlaylistRemoveAll,
    /// Select every track.
    PlaylistSelectAll,
    /// Select no track.
    PlaylistSelectNone,
    /// Invert the selection.
    PlaylistInvertSelection,
    /// Show the file information of the selected track.
    PlaylistFileInfo,
    /// Sort the playlist by title.
    PlaylistSort,
    /// The playlist's other options.
    PlaylistMiscOptions,
    /// Save the playlist to a file.
    PlaylistSaveList,
    /// Load a playlist from a file.
    PlaylistLoadList,
}

/// One entry of a menu level.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuItem {
    /// A separator line.
    Separator,
    /// A leaf that performs a command.
    Command(MenuCommand),
    /// A leaf that opens a submenu.
    Submenu {
        /// The command the submenu belongs to.
        command: MenuCommand,
        /// The entries of the submenu.
        items: Vec<MenuItem>,
    },
}

/// How a menu entry is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuState {
    /// The entry works.
    Enabled,
    /// The entry works and is ticked.
    Checked,
    /// The entry is drawn, but does nothing.
    Disabled,
}

/// The metrics of a menu, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuMetrics {
    /// The frame around the menu.
    pub border: i32,
    /// The height of an entry.
    pub item_height: i32,
    /// The height of a separator.
    pub separator_height: i32,
    /// The space between the frame and the entries.
    pub padding: i32,
    /// The width of the column the tick is drawn in.
    pub check_width: i32,
    /// The width of the column the submenu arrow is drawn in.
    pub arrow_width: i32,
    /// The narrowest a menu may be.
    pub min_width: i32,
}

impl Default for MenuMetrics {
    fn default() -> Self {
        Self {
            border: 1,
            item_height: 11,
            separator_height: 3,
            padding: 3,
            check_width: 7,
            arrow_width: 5,
            min_width: 60,
        }
    }
}

/// The computed layout of one menu level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuLayout {
    /// The width of the menu, in logical pixels.
    pub width: i32,
    /// The height of the menu, in logical pixels.
    pub height: i32,
    /// The rectangle of every entry, in order.
    ///
    /// A separator's rectangle has no width, so it can never be clicked.
    pub items: Vec<Rect>,
    /// The rectangle of every submenu arrow, in order.
    pub arrows: Vec<Rect>,
}

/// The gap between an entry's label and its accelerator.
const ACCELERATOR_GAP: i32 = 4;

/// The label of an entry, if it has one.
fn item_command(item: &MenuItem) -> Option<MenuCommand> {
    match item {
        MenuItem::Separator => None,
        MenuItem::Command(command) | MenuItem::Submenu { command, .. } => Some(*command),
    }
}

/// The width the entries need: the tick column, the widest label, the gap, the
/// widest accelerator and the arrow column.
fn content_width(items: &[MenuItem], metrics: &MenuMetrics) -> i32 {
    let label = items
        .iter()
        .filter_map(item_command)
        .map(|command| text_width(current(command.label())))
        .max()
        .unwrap_or(0);
    let accelerator = items
        .iter()
        .filter_map(item_command)
        .map(|command| command.accelerator_text().map_or(0, text_width))
        .max()
        .unwrap_or(0);
    metrics.check_width + label + ACCELERATOR_GAP + accelerator + metrics.arrow_width
}

/// Computes the layout of a menu level.
#[must_use]
pub fn layout_menu(items: &[MenuItem], metrics: &MenuMetrics) -> MenuLayout {
    let content = content_width(items, metrics);
    let width = (metrics.border + metrics.padding) * 2 + content;
    let width = width.max(metrics.min_width);

    let inner_left = metrics.border + metrics.padding;
    let inner_right = width - metrics.border - metrics.padding;
    let content = inner_right - inner_left;

    let mut item_rects = Vec::with_capacity(items.len());
    let mut arrows = Vec::new();
    let mut y = metrics.border;
    for item in items {
        let rect = match item {
            MenuItem::Separator => Rect::new(inner_left, y, 0, metrics.separator_height),
            MenuItem::Command(_) => Rect::new(inner_left, y, content, metrics.item_height),
            MenuItem::Submenu { .. } => {
                arrows.push(Rect::new(
                    inner_right - metrics.arrow_width,
                    y,
                    metrics.arrow_width,
                    metrics.item_height,
                ));
                Rect::new(inner_left, y, content, metrics.item_height)
            }
        };
        y += rect.height;
        item_rects.push(rect);
    }

    MenuLayout {
        width,
        height: y + metrics.border,
        items: item_rects,
        arrows,
    }
}

/// Returns the index of the entry at `(x, y)`, if there is one.
///
/// A separator has no width, so it is never returned.
#[must_use]
pub fn hit_test_menu(layout: &MenuLayout, x: i32, y: i32) -> Option<usize> {
    layout.items.iter().position(|rect| rect.contains(x, y))
}

/// Draws a right-pointing triangle at `(x, y)`, three pixels wide and high.
fn draw_arrow(canvas: &mut impl Canvas, x: i32, y: i32, color: crate::canvas::Color) {
    for row in 0..3 {
        canvas.fill_rect(Rect::new(x, y + row, row + 1, 1), color);
    }
}

/// Draws a menu level into `canvas`.
///
/// The level is drawn at `origin`, in logical pixels: the root of a menu
/// tree starts at the canvas' top-left corner, and a submenu starts beside
/// the entry that opened it.
pub fn draw_menu(
    canvas: &mut impl Canvas,
    items: &[MenuItem],
    layout: &MenuLayout,
    origin: (i32, i32),
    context: &MenuContext,
    hovered: Option<usize>,
    skin: &Skin,
) {
    let metrics = MenuMetrics::default();
    // The level's own coordinates are moved by its origin.
    let at = |rect: Rect| {
        Rect::new(
            rect.x + origin.0,
            rect.y + origin.1,
            rect.width,
            rect.height,
        )
    };
    let x = |value: i32| value + origin.0;
    let y = |value: i32| value + origin.1;
    let whole = at(Rect::new(0, 0, layout.width, layout.height));
    canvas.fill_rect(whole, skin.panel);

    // The frame and the separators share the background colour.
    canvas.fill_rect(
        at(Rect::new(0, 0, layout.width, metrics.border)),
        skin.background,
    );
    canvas.fill_rect(
        at(Rect::new(
            0,
            layout.height - metrics.border,
            layout.width,
            metrics.border,
        )),
        skin.background,
    );
    canvas.fill_rect(
        at(Rect::new(0, 0, metrics.border, layout.height)),
        skin.background,
    );
    canvas.fill_rect(
        at(Rect::new(
            layout.width - metrics.border,
            0,
            metrics.border,
            layout.height,
        )),
        skin.background,
    );

    for (index, item) in items.iter().enumerate() {
        let rect = layout.items[index];
        if matches!(item, MenuItem::Separator) {
            canvas.fill_rect(
                at(Rect::new(
                    metrics.border,
                    rect.y,
                    layout.width - 2 * metrics.border,
                    rect.height,
                )),
                skin.background,
            );
            continue;
        }
        let Some(command) = item_command(item) else {
            continue;
        };
        let state = command.state(context);
        let hovered_item = hovered == Some(index);

        if hovered_item {
            canvas.fill_rect(at(rect), skin.button_active);
        }

        let text = if hovered_item {
            skin.button_text
        } else if state == MenuState::Disabled {
            skin.dim_text
        } else {
            skin.text
        };

        let label = current(command.label());
        let label_x = rect.x + metrics.check_width;
        canvas.draw_text(x(label_x), y(rect.y + 2), label, text, 1);

        if let Some(accelerator) = command.accelerator_text() {
            let width = text_width(accelerator);
            let right = rect.right() - metrics.arrow_width;
            canvas.draw_text(
                x(right - width),
                y(rect.y + 2),
                accelerator,
                skin.dim_text,
                1,
            );
        }

        if state == MenuState::Checked {
            draw_check(canvas, x(rect.x), y(rect.y + 4), skin.text);
        }
    }

    let mut arrow = 0;
    for item in items {
        if !matches!(item, MenuItem::Submenu { .. }) {
            continue;
        }
        let Some(rect) = layout.arrows.get(arrow) else {
            break;
        };
        draw_arrow(canvas, x(rect.x + 1), y(rect.y + 4), skin.text);
        arrow += 1;
    }
}

/// Draws the tick of a checked menu entry.
///
/// The built-in font has no checkmark, so the tick is drawn as pixels.
fn draw_check(canvas: &mut impl Canvas, x: i32, y: i32, color: Color) {
    canvas.fill_rect(Rect::new(x, y + 2, 1, 1), color);
    canvas.fill_rect(Rect::new(x + 1, y + 3, 1, 1), color);
    canvas.fill_rect(Rect::new(x + 2, y + 2, 1, 1), color);
    canvas.fill_rect(Rect::new(x + 3, y + 1, 1, 1), color);
    canvas.fill_rect(Rect::new(x + 4, y, 1, 1), color);
}

/// The state the menu is built from.
// The four switches are the menu's own options; grouping them into a struct of
// flags would hide which option a flag belongs to.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuContext {
    /// Whether the time display shows the elapsed or the remaining time.
    pub time_mode: TimeMode,
    /// Whether the windows stay above the other applications.
    pub always_on_top: bool,
    /// Whether the windows are drawn at twice the size.
    pub double_size: bool,
    /// Whether the window can be dragged from its background.
    pub easy_move: bool,
    /// The player's repeat mode.
    pub repeat: RepeatMode,
    /// Whether the player shuffles the playlist.
    pub shuffle: bool,
}

/// A key a binding needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuKey {
    /// A printable character, matched without regard to case.
    Character(char),
    /// The left arrow key.
    Left,
    /// The right arrow key.
    Right,
    /// The `F4` key.
    F4,
    /// The `1` key on the numeric keypad.
    Numpad1,
    /// The `3` key on the numeric keypad.
    Numpad3,
}

/// The modifier keys a binding needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MenuModifiers {
    /// The control key.
    pub control: bool,
    /// The shift key.
    pub shift: bool,
    /// The alt key.
    pub alt: bool,
}

impl MenuModifiers {
    /// No modifier key.
    pub const NONE: Self = Self {
        control: false,
        shift: false,
        alt: false,
    };

    /// The control key alone.
    pub const CONTROL: Self = Self {
        control: true,
        shift: false,
        alt: false,
    };

    /// The shift key alone.
    pub const SHIFT: Self = Self {
        control: false,
        shift: true,
        alt: false,
    };

    /// The alt key alone.
    pub const ALT: Self = Self {
        control: false,
        shift: false,
        alt: true,
    };

    /// The control and shift keys together.
    pub const CONTROL_SHIFT: Self = Self {
        control: true,
        shift: true,
        alt: false,
    };
}

/// A key combination that performs a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Accelerator {
    /// The key.
    pub key: MenuKey,
    /// The modifier keys.
    pub modifiers: MenuModifiers,
}

/// What performing a menu command does.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuOutcome {
    /// The application performs it.
    Action(UiAction),
    /// The host performs it.
    Host(HostCommand),
}

/// A command only the host can carry out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HostCommand {
    /// Open the file dialog and play the chosen files.
    OpenFilesAndPlay,
    /// Open the file dialog and add the chosen files to the playlist.
    AddFilesToPlaylist,
    /// Open the skin dialog and load the chosen skin.
    OpenSkinDialog,
    /// Load the built-in skin.
    LoadBuiltinSkin,
    /// Keep the windows above the other applications.
    SetAlwaysOnTop(bool),
    /// Draw the windows at twice the size.
    SetDoubleSize(bool),
    /// Drag the window from its background.
    SetEasyMove(bool),
    /// Show or hide a window.
    ToggleWindow(WindowKind),
    /// Seek a number of seconds.
    SeekRelative(f32),
    /// Play the playlist entry an offset away.
    PlayOffset(i32),
    /// Play the first playlist entry.
    PlayFirst,
    /// Play the last playlist entry.
    PlayLast,
    /// Quit the application.
    Quit,
}

/// What a key combination performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuBindingAction {
    /// A menu command.
    Command(MenuCommand),
    /// The time display mode is toggled.
    ToggleTimeMode,
}

/// A key combination the application performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuBinding {
    /// The key combination.
    pub accelerator: Accelerator,
    /// What it performs.
    pub action: MenuBindingAction,
}

/// Every key combination the application performs, in the original's order.
///
/// The commands whose accelerator the original prints but rustamp cannot perform — the
/// disabled leaves — have no binding here, so a hint and a binding always agree.
pub const BINDINGS: &[MenuBinding] = &[
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('l'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::File),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('e'),
            modifiers: MenuModifiers::ALT,
        },
        action: MenuBindingAction::Command(MenuCommand::PlaylistEditor),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('g'),
            modifiers: MenuModifiers::ALT,
        },
        action: MenuBindingAction::Command(MenuCommand::Equalizer),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('s'),
            modifiers: MenuModifiers::ALT,
        },
        action: MenuBindingAction::Command(MenuCommand::SkinBrowser),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('t'),
            modifiers: MenuModifiers::CONTROL,
        },
        action: MenuBindingAction::ToggleTimeMode,
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('a'),
            modifiers: MenuModifiers::CONTROL,
        },
        action: MenuBindingAction::Command(MenuCommand::AlwaysOnTop),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('d'),
            modifiers: MenuModifiers::CONTROL,
        },
        action: MenuBindingAction::Command(MenuCommand::DoubleSize),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('e'),
            modifiers: MenuModifiers::CONTROL,
        },
        action: MenuBindingAction::Command(MenuCommand::EasyMove),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('r'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::Repeat),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('s'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::Shuffle),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('z'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::Previous),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('x'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::PlayItem),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('c'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::Pause),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('v'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::Stop),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('b'),
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::Next),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Left,
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::BackFiveSeconds),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Right,
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::ForwardFiveSeconds),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('z'),
            modifiers: MenuModifiers::CONTROL,
        },
        action: MenuBindingAction::Command(MenuCommand::StartOfList),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('b'),
            modifiers: MenuModifiers::CONTROL,
        },
        action: MenuBindingAction::Command(MenuCommand::EndOfList),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Numpad1,
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::TenTracksBack),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Numpad3,
            modifiers: MenuModifiers::NONE,
        },
        action: MenuBindingAction::Command(MenuCommand::TenTracksForward),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::Character('k'),
            modifiers: MenuModifiers::CONTROL_SHIFT,
        },
        action: MenuBindingAction::Command(MenuCommand::StartStopPlugIn),
    },
    MenuBinding {
        accelerator: Accelerator {
            key: MenuKey::F4,
            modifiers: MenuModifiers::ALT,
        },
        action: MenuBindingAction::Command(MenuCommand::Exit),
    },
];

impl MenuCommand {
    /// The label the entry draws.
    #[must_use]
    pub const fn label(self) -> StringId {
        match self {
            Self::About => StringId::MenuAbout,
            Self::PlaylistAddFile => StringId::PlaylistAddFile,
            Self::PlaylistAddDirectory => StringId::PlaylistAddDirectory,
            Self::PlaylistAddUrl => StringId::PlaylistAddUrl,
            Self::PlaylistRemoveSelected => StringId::PlaylistRemoveSelected,
            Self::PlaylistCrop => StringId::PlaylistCrop,
            Self::PlaylistRemoveAll => StringId::PlaylistRemoveAll,
            Self::PlaylistSelectAll => StringId::PlaylistSelectAll,
            Self::PlaylistSelectNone => StringId::PlaylistSelectNone,
            Self::PlaylistInvertSelection => StringId::PlaylistInvertSelection,
            Self::PlaylistFileInfo => StringId::PlaylistFileInfo,
            Self::PlaylistSort => StringId::PlaylistSort,
            Self::PlaylistMiscOptions => StringId::PlaylistMiscOptions,
            Self::PlaylistSaveList => StringId::PlaylistSaveList,
            Self::PlaylistLoadList => StringId::PlaylistLoadList,
            Self::Play => StringId::MenuPlay,
            Self::File => StringId::MenuFile,
            Self::Url => StringId::MenuUrl,
            Self::Folder => StringId::MenuFolder,
            Self::Bookmark => StringId::MenuBookmark,
            Self::NoBookmarks => StringId::MenuNoBookmarks,
            Self::ViewFileInfo => StringId::MenuViewFileInfo,
            Self::Bookmarks => StringId::MenuBookmarks,
            Self::EditBookmarks => StringId::MenuEditBookmarks,
            Self::AddBookmark => StringId::MenuAddBookmark,
            Self::MainWindow => StringId::MenuMainWindow,
            Self::PlaylistEditor => StringId::MenuPlaylistEditor,
            Self::Equalizer => StringId::MenuEqualizer,
            Self::Video => StringId::MenuVideo,
            Self::Options => StringId::MenuOptions,
            Self::Preferences => StringId::MenuPreferences,
            Self::Skins => StringId::MenuSkins,
            Self::SkinBrowser => StringId::MenuSkinBrowser,
            Self::GetMoreSkins => StringId::MenuGetMoreSkins,
            Self::WinampClassic => StringId::MenuWinampClassic,
            Self::TimeElapsed => StringId::MenuTimeElapsed,
            Self::TimeRemaining => StringId::MenuTimeRemaining,
            Self::AlwaysOnTop => StringId::MenuAlwaysOnTop,
            Self::DoubleSize => StringId::MenuDoubleSize,
            Self::EasyMove => StringId::MenuEasyMove,
            Self::Repeat => StringId::MenuRepeat,
            Self::Shuffle => StringId::MenuShuffle,
            Self::Playback => StringId::MenuPlayback,
            Self::Previous => StringId::MenuPrevious,
            Self::PlayItem => StringId::MenuPlayItem,
            Self::Pause => StringId::MenuPause,
            Self::Stop => StringId::MenuStop,
            Self::Next => StringId::MenuNext,
            Self::StopFadeout => StringId::MenuStopFadeout,
            Self::StopAfterCurrent => StringId::MenuStopAfterCurrent,
            Self::BackFiveSeconds => StringId::MenuBackFiveSeconds,
            Self::ForwardFiveSeconds => StringId::MenuForwardFiveSeconds,
            Self::StartOfList => StringId::MenuStartOfList,
            Self::EndOfList => StringId::MenuEndOfList,
            Self::TenTracksBack => StringId::MenuTenTracksBack,
            Self::TenTracksForward => StringId::MenuTenTracksForward,
            Self::JumpToTime => StringId::MenuJumpToTime,
            Self::JumpToFile => StringId::MenuJumpToFile,
            Self::Visualization => StringId::MenuVisualization,
            Self::StartStopPlugIn => StringId::MenuStartStopPlugIn,
            Self::ConfigurePlugIn => StringId::MenuConfigurePlugIn,
            Self::SelectPlugIn => StringId::MenuSelectPlugIn,
            Self::Help => StringId::MenuHelp,
            Self::Exit => StringId::MenuExit,
        }
    }

    /// The accelerator the original prints next to the label.
    ///
    /// This is what the original writes after the tab in its menu; it is not always a
    /// combination rustamp binds. [`MenuCommand::accelerator`] is.
    #[must_use]
    pub const fn accelerator_text(self) -> Option<&'static str> {
        match self {
            Self::About => Some("Ctrl+F1"),
            Self::File => Some("L"),
            Self::Url => Some("Ctrl+L"),
            Self::Folder => Some("Shift+L"),
            Self::ViewFileInfo => Some("Alt+3"),
            Self::EditBookmarks => Some("Ctrl+Alt+I"),
            Self::AddBookmark => Some("Ctrl+Alt+B"),
            Self::MainWindow => Some("Alt+W"),
            Self::PlaylistEditor => Some("Alt+E"),
            Self::Equalizer => Some("Alt+G"),
            Self::Video => Some("Alt+V"),
            Self::Preferences => Some("Ctrl+P"),
            Self::SkinBrowser => Some("Alt+S"),
            Self::TimeElapsed | Self::TimeRemaining => Some("Ctrl+T toggles"),
            Self::AlwaysOnTop => Some("Ctrl+A"),
            Self::DoubleSize => Some("Ctrl+D"),
            Self::EasyMove => Some("Ctrl+E"),
            Self::Repeat => Some("R"),
            Self::Shuffle => Some("S"),
            Self::Previous => Some("Z"),
            Self::PlayItem => Some("X"),
            Self::Pause => Some("C"),
            Self::Stop => Some("V"),
            Self::Next => Some("B"),
            Self::StopFadeout => Some("Shift+V"),
            Self::StopAfterCurrent => Some("Ctrl+V"),
            Self::BackFiveSeconds => Some("Left"),
            Self::ForwardFiveSeconds => Some("Right"),
            Self::StartOfList => Some("Ctrl+Z"),
            Self::EndOfList => Some("Ctrl+B"),
            Self::TenTracksBack => Some("Num. 1"),
            Self::TenTracksForward => Some("Num. 3"),
            Self::JumpToTime => Some("Ctrl+J"),
            Self::JumpToFile => Some("J"),
            Self::StartStopPlugIn => Some("Ctrl+Shift+K"),
            Self::ConfigurePlugIn => Some("Alt+K"),
            Self::SelectPlugIn => Some("Ctrl+K"),
            Self::Help => Some("F1"),
            Self::Exit => Some("Alt+F4"),
            Self::Play
            | Self::Bookmark
            | Self::NoBookmarks
            | Self::Bookmarks
            | Self::Options
            | Self::Skins
            | Self::GetMoreSkins
            | Self::WinampClassic
            | Self::Playback
            | Self::Visualization
            | Self::PlaylistAddFile
            | Self::PlaylistAddDirectory
            | Self::PlaylistAddUrl
            | Self::PlaylistRemoveSelected
            | Self::PlaylistCrop
            | Self::PlaylistRemoveAll
            | Self::PlaylistSelectAll
            | Self::PlaylistSelectNone
            | Self::PlaylistInvertSelection
            | Self::PlaylistFileInfo
            | Self::PlaylistSort
            | Self::PlaylistMiscOptions
            | Self::PlaylistSaveList
            | Self::PlaylistLoadList => None,
        }
    }

    /// The key combination that performs this command, if rustamp binds one.
    ///
    /// The disabled leaves print an accelerator the original gives them but rustamp has
    /// nothing to perform, so they have no binding. The binding table is the only place
    /// the combinations live, so a hint and a binding cannot drift apart.
    #[must_use]
    pub fn accelerator(self) -> Option<Accelerator> {
        BINDINGS.iter().find_map(|binding| match binding.action {
            MenuBindingAction::Command(command) if command == self => Some(binding.accelerator),
            _ => None,
        })
    }

    /// Whether rustamp can perform this command.
    ///
    /// The unsupported commands are drawn disabled, the way the original marks the items
    /// it cannot offer.
    #[must_use]
    pub const fn is_supported(self) -> bool {
        !matches!(
            self,
            Self::About
                | Self::Url
                | Self::Folder
                | Self::NoBookmarks
                | Self::ViewFileInfo
                | Self::EditBookmarks
                | Self::AddBookmark
                | Self::MainWindow
                | Self::Video
                | Self::Preferences
                | Self::GetMoreSkins
                | Self::StopFadeout
                | Self::StopAfterCurrent
                | Self::JumpToTime
                | Self::JumpToFile
                | Self::ConfigurePlugIn
                | Self::SelectPlugIn
                | Self::Help
                | Self::PlaylistAddDirectory
                | Self::PlaylistAddUrl
                | Self::PlaylistCrop
                | Self::PlaylistFileInfo
                | Self::PlaylistMiscOptions
                | Self::PlaylistSaveList
                | Self::PlaylistLoadList
        )
    }

    /// How the command is drawn in the current state.
    #[must_use]
    pub fn state(self, context: &MenuContext) -> MenuState {
        if !self.is_supported() {
            return MenuState::Disabled;
        }
        let checked = match self {
            Self::TimeElapsed => context.time_mode == TimeMode::Elapsed,
            Self::TimeRemaining => context.time_mode == TimeMode::Remaining,
            Self::AlwaysOnTop => context.always_on_top,
            Self::DoubleSize => context.double_size,
            Self::EasyMove => context.easy_move,
            Self::Repeat => context.repeat != RepeatMode::Off,
            Self::Shuffle => context.shuffle,
            _ => false,
        };
        if checked {
            MenuState::Checked
        } else {
            MenuState::Enabled
        }
    }
}

/// The skins submenu, the same four entries under Options and at the root.
fn skins_submenu() -> Vec<MenuItem> {
    vec![
        MenuItem::Command(MenuCommand::SkinBrowser),
        MenuItem::Command(MenuCommand::GetMoreSkins),
        MenuItem::Separator,
        MenuItem::Command(MenuCommand::WinampClassic),
    ]
}

/// The menu the playlist's add button opens.
#[must_use]
pub fn playlist_add_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::Command(MenuCommand::PlaylistAddFile),
        MenuItem::Command(MenuCommand::PlaylistAddDirectory),
        MenuItem::Command(MenuCommand::PlaylistAddUrl),
    ]
}

/// The menu the playlist's remove button opens.
#[must_use]
pub fn playlist_remove_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::Command(MenuCommand::PlaylistRemoveSelected),
        MenuItem::Command(MenuCommand::PlaylistCrop),
        MenuItem::Separator,
        MenuItem::Command(MenuCommand::PlaylistRemoveAll),
    ]
}

/// The menu the playlist's select button opens.
#[must_use]
pub fn playlist_select_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::Command(MenuCommand::PlaylistSelectAll),
        MenuItem::Command(MenuCommand::PlaylistSelectNone),
        MenuItem::Command(MenuCommand::PlaylistInvertSelection),
    ]
}

/// The menu the playlist's misc button opens.
#[must_use]
pub fn playlist_misc_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::Command(MenuCommand::PlaylistFileInfo),
        MenuItem::Command(MenuCommand::PlaylistSort),
        MenuItem::Separator,
        MenuItem::Command(MenuCommand::PlaylistMiscOptions),
    ]
}

/// The menu the playlist's list button opens.
#[must_use]
pub fn playlist_list_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::Command(MenuCommand::PlaylistSaveList),
        MenuItem::Command(MenuCommand::PlaylistLoadList),
    ]
}

/// The main menu, in the original's order.
#[must_use]
pub fn main_menu(_context: &MenuContext) -> Vec<MenuItem> {
    vec![
        MenuItem::Command(MenuCommand::About),
        MenuItem::Separator,
        MenuItem::Submenu {
            command: MenuCommand::Play,
            items: vec![
                MenuItem::Command(MenuCommand::File),
                MenuItem::Command(MenuCommand::Url),
                MenuItem::Command(MenuCommand::Folder),
                MenuItem::Separator,
                MenuItem::Submenu {
                    command: MenuCommand::Bookmark,
                    items: vec![MenuItem::Command(MenuCommand::NoBookmarks)],
                },
            ],
        },
        MenuItem::Command(MenuCommand::ViewFileInfo),
        MenuItem::Submenu {
            command: MenuCommand::Bookmarks,
            items: vec![
                MenuItem::Command(MenuCommand::EditBookmarks),
                MenuItem::Command(MenuCommand::AddBookmark),
                MenuItem::Separator,
            ],
        },
        MenuItem::Separator,
        MenuItem::Command(MenuCommand::MainWindow),
        MenuItem::Command(MenuCommand::PlaylistEditor),
        MenuItem::Command(MenuCommand::Equalizer),
        MenuItem::Command(MenuCommand::Video),
        MenuItem::Separator,
        MenuItem::Submenu {
            command: MenuCommand::Options,
            items: vec![
                MenuItem::Command(MenuCommand::Preferences),
                MenuItem::Submenu {
                    command: MenuCommand::Skins,
                    items: skins_submenu(),
                },
                MenuItem::Separator,
                MenuItem::Command(MenuCommand::TimeElapsed),
                MenuItem::Command(MenuCommand::TimeRemaining),
                MenuItem::Separator,
                MenuItem::Command(MenuCommand::AlwaysOnTop),
                MenuItem::Command(MenuCommand::DoubleSize),
                MenuItem::Command(MenuCommand::EasyMove),
                MenuItem::Separator,
                MenuItem::Command(MenuCommand::Repeat),
                MenuItem::Command(MenuCommand::Shuffle),
            ],
        },
        MenuItem::Submenu {
            command: MenuCommand::Playback,
            items: vec![
                MenuItem::Command(MenuCommand::Previous),
                MenuItem::Command(MenuCommand::PlayItem),
                MenuItem::Command(MenuCommand::Pause),
                MenuItem::Command(MenuCommand::Stop),
                MenuItem::Command(MenuCommand::Next),
                MenuItem::Separator,
                MenuItem::Command(MenuCommand::StopFadeout),
                MenuItem::Command(MenuCommand::StopAfterCurrent),
                MenuItem::Command(MenuCommand::BackFiveSeconds),
                MenuItem::Command(MenuCommand::ForwardFiveSeconds),
                MenuItem::Command(MenuCommand::StartOfList),
                MenuItem::Command(MenuCommand::EndOfList),
                MenuItem::Command(MenuCommand::TenTracksBack),
                MenuItem::Command(MenuCommand::TenTracksForward),
                MenuItem::Separator,
                MenuItem::Command(MenuCommand::JumpToTime),
                MenuItem::Command(MenuCommand::JumpToFile),
            ],
        },
        MenuItem::Submenu {
            command: MenuCommand::Visualization,
            items: vec![
                MenuItem::Command(MenuCommand::StartStopPlugIn),
                MenuItem::Command(MenuCommand::ConfigurePlugIn),
                MenuItem::Command(MenuCommand::SelectPlugIn),
            ],
        },
        MenuItem::Submenu {
            command: MenuCommand::Skins,
            items: skins_submenu(),
        },
        MenuItem::Separator,
        MenuItem::Command(MenuCommand::Help),
        MenuItem::Separator,
        MenuItem::Command(MenuCommand::Exit),
    ]
}

/// What performing `command` does, or `None` when it is disabled.
#[must_use]
pub fn menu_outcome(command: MenuCommand, context: &MenuContext) -> Option<MenuOutcome> {
    if !command.is_supported() {
        return None;
    }
    if let Some(action) = application_action(command) {
        return Some(MenuOutcome::Action(action));
    }
    host_action(command, *context).map(MenuOutcome::Host)
}

/// The action the application performs for `command`, if it is the application's.
fn application_action(command: MenuCommand) -> Option<UiAction> {
    let action = match command {
        MenuCommand::TimeElapsed => UiAction::SetTimeMode(TimeMode::Elapsed),
        MenuCommand::TimeRemaining => UiAction::SetTimeMode(TimeMode::Remaining),
        MenuCommand::Previous => UiAction::Previous,
        MenuCommand::PlayItem => UiAction::Play,
        MenuCommand::Pause => UiAction::Pause,
        MenuCommand::Stop => UiAction::Stop,
        MenuCommand::Next => UiAction::Next,
        MenuCommand::Repeat => UiAction::CycleRepeat,
        MenuCommand::Shuffle => UiAction::ToggleShuffle,
        MenuCommand::PlaylistRemoveSelected => UiAction::RemoveSelected,
        MenuCommand::PlaylistRemoveAll => UiAction::RemoveAll,
        MenuCommand::PlaylistSelectAll => UiAction::SelectAll,
        MenuCommand::PlaylistSelectNone => UiAction::SelectNone,
        MenuCommand::PlaylistInvertSelection => UiAction::InvertSelection,
        MenuCommand::PlaylistSort => UiAction::SortPlaylist,
        _ => return None,
    };
    Some(action)
}

/// The command the host performs for `command`, if it is the host's.
fn host_action(command: MenuCommand, context: MenuContext) -> Option<HostCommand> {
    let host = match command {
        MenuCommand::File => HostCommand::OpenFilesAndPlay,
        MenuCommand::PlaylistAddFile => HostCommand::AddFilesToPlaylist,
        MenuCommand::SkinBrowser => HostCommand::OpenSkinDialog,
        MenuCommand::WinampClassic => HostCommand::LoadBuiltinSkin,
        MenuCommand::AlwaysOnTop => HostCommand::SetAlwaysOnTop(!context.always_on_top),
        MenuCommand::DoubleSize => HostCommand::SetDoubleSize(!context.double_size),
        MenuCommand::EasyMove => HostCommand::SetEasyMove(!context.easy_move),
        MenuCommand::PlaylistEditor => HostCommand::ToggleWindow(WindowKind::Playlist),
        MenuCommand::Equalizer => HostCommand::ToggleWindow(WindowKind::Equalizer),
        MenuCommand::StartStopPlugIn => HostCommand::ToggleWindow(WindowKind::Visualization),
        MenuCommand::BackFiveSeconds => HostCommand::SeekRelative(-5.0),
        MenuCommand::ForwardFiveSeconds => HostCommand::SeekRelative(5.0),
        MenuCommand::StartOfList => HostCommand::PlayFirst,
        MenuCommand::EndOfList => HostCommand::PlayLast,
        MenuCommand::TenTracksBack => HostCommand::PlayOffset(-10),
        MenuCommand::TenTracksForward => HostCommand::PlayOffset(10),
        MenuCommand::Exit => HostCommand::Quit,
        _ => return None,
    };
    Some(host)
}
