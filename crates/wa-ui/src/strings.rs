//! Localised user-visible strings.
//!
//! Every string the interface draws has an entry in [`StringId`]. The English text is
//! embedded in the binary (`locales/en.toml`), German is embedded as well
//! (`locales/de.toml`), and a locale file in `data_dir/locales/<locale>.toml` overrides
//! the embedded entries for that locale. A missing file or a missing key falls back to
//! the embedded English text.
//!
//! The key of an entry in a locale file is the snake_case name of its [`StringId`]
//! variant, as returned by [`StringId::key`]; the mapping is listed there.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{LazyLock, OnceLock};

/// The embedded English table.
const ENGLISH_TOML: &str = include_str!("../locales/en.toml");
/// The embedded German table.
const GERMAN_TOML: &str = include_str!("../locales/de.toml");

/// One string the interface renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StringId {
    /// Title drawn in the main window title bar when the skin has no title bar art.
    AppTitle,
    /// Title of the main window.
    WindowTitleMain,
    /// Title of the equalizer window.
    WindowTitleEqualizer,
    /// Title of the playlist window.
    WindowTitlePlaylist,
    /// Title of the visualisation window.
    WindowTitleVisualization,
    /// Title bar text of the equalizer window.
    EqualizerTitle,
    /// Label of the equalizer preamp slider.
    EqualizerPreamp,
    /// Title bar text of the playlist window.
    PlaylistTitle,
    /// Footer of the playlist window, formatted with `count`.
    PlaylistTrackCount,
    /// Title bar text of the visualisation window.
    VisualizationTitle,
    /// Footer of the visualisation window, naming the frequency range.
    VisualizationFrequencyRange,
    /// Info line of the main window, formatted with `rate` and `channels`.
    MainInfoFormat,
    /// Label of the shuffle toggle.
    ToggleShuffle,
    /// Label of the repeat toggle.
    ToggleRepeat,
    /// Label of the equalizer toggle.
    ToggleEqualizer,
    /// Label of the playlist toggle.
    TogglePlaylist,
    /// Label of the previous-track transport button.
    TransportPrevious,
    /// Label of the play transport button.
    TransportPlay,
    /// Label of the pause transport button.
    TransportPause,
    /// Label of the stop transport button.
    TransportStop,
    /// Label of the next-track transport button.
    TransportNext,
    /// Label of the eject transport button.
    TransportEject,
    /// Message for a window that could not be created, formatted with `window` and
    /// `error`.
    ErrorWindowCreate,
    /// Message for a skin that could not be loaded, formatted with `path` and `error`.
    ErrorSkinLoad,
    /// Message for a skin file that could not be loaded, formatted with `path` and
    /// `error`.
    ErrorSkinLoadFile,
}

impl StringId {
    /// Every string the interface renders.
    pub const ALL: &'static [Self] = &[
        Self::AppTitle,
        Self::WindowTitleMain,
        Self::WindowTitleEqualizer,
        Self::WindowTitlePlaylist,
        Self::WindowTitleVisualization,
        Self::EqualizerTitle,
        Self::EqualizerPreamp,
        Self::PlaylistTitle,
        Self::PlaylistTrackCount,
        Self::VisualizationTitle,
        Self::VisualizationFrequencyRange,
        Self::MainInfoFormat,
        Self::ToggleShuffle,
        Self::ToggleRepeat,
        Self::ToggleEqualizer,
        Self::TogglePlaylist,
        Self::TransportPrevious,
        Self::TransportPlay,
        Self::TransportPause,
        Self::TransportStop,
        Self::TransportNext,
        Self::TransportEject,
        Self::ErrorWindowCreate,
        Self::ErrorSkinLoad,
        Self::ErrorSkinLoadFile,
    ];

    /// The key of this string in a locale file.
    ///
    /// The key is the snake_case name of the variant:
    ///
    /// | Variant | Key |
    /// | --- | --- |
    /// | `AppTitle` | `app_title` |
    /// | `WindowTitleMain` | `window_title_main` |
    /// | `WindowTitleEqualizer` | `window_title_equalizer` |
    /// | `WindowTitlePlaylist` | `window_title_playlist` |
    /// | `WindowTitleVisualization` | `window_title_visualization` |
    /// | `EqualizerTitle` | `equalizer_title` |
    /// | `EqualizerPreamp` | `equalizer_preamp` |
    /// | `PlaylistTitle` | `playlist_title` |
    /// | `PlaylistTrackCount` | `playlist_track_count` |
    /// | `VisualizationTitle` | `visualization_title` |
    /// | `VisualizationFrequencyRange` | `visualization_frequency_range` |
    /// | `MainInfoFormat` | `main_info_format` |
    /// | `ToggleShuffle` | `toggle_shuffle` |
    /// | `ToggleRepeat` | `toggle_repeat` |
    /// | `ToggleEqualizer` | `toggle_equalizer` |
    /// | `TogglePlaylist` | `toggle_playlist` |
    /// | `TransportPrevious` | `transport_previous` |
    /// | `TransportPlay` | `transport_play` |
    /// | `TransportPause` | `transport_pause` |
    /// | `TransportStop` | `transport_stop` |
    /// | `TransportNext` | `transport_next` |
    /// | `TransportEject` | `transport_eject` |
    /// | `ErrorWindowCreate` | `error_window_create` |
    /// | `ErrorSkinLoad` | `error_skin_load` |
    /// | `ErrorSkinLoadFile` | `error_skin_load_file` |
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::AppTitle => "app_title",
            Self::WindowTitleMain => "window_title_main",
            Self::WindowTitleEqualizer => "window_title_equalizer",
            Self::WindowTitlePlaylist => "window_title_playlist",
            Self::WindowTitleVisualization => "window_title_visualization",
            Self::EqualizerTitle => "equalizer_title",
            Self::EqualizerPreamp => "equalizer_preamp",
            Self::PlaylistTitle => "playlist_title",
            Self::PlaylistTrackCount => "playlist_track_count",
            Self::VisualizationTitle => "visualization_title",
            Self::VisualizationFrequencyRange => "visualization_frequency_range",
            Self::MainInfoFormat => "main_info_format",
            Self::ToggleShuffle => "toggle_shuffle",
            Self::ToggleRepeat => "toggle_repeat",
            Self::ToggleEqualizer => "toggle_equalizer",
            Self::TogglePlaylist => "toggle_playlist",
            Self::TransportPrevious => "transport_previous",
            Self::TransportPlay => "transport_play",
            Self::TransportPause => "transport_pause",
            Self::TransportStop => "transport_stop",
            Self::TransportNext => "transport_next",
            Self::TransportEject => "transport_eject",
            Self::ErrorWindowCreate => "error_window_create",
            Self::ErrorSkinLoad => "error_skin_load",
            Self::ErrorSkinLoadFile => "error_skin_load_file",
        }
    }

    /// The string with the key `key`, if there is one.
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|id| id.key() == key)
    }
}

/// A table of localised strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strings {
    table: BTreeMap<StringId, String>,
}

impl Strings {
    /// Loads the table for `locale`.
    ///
    /// The locale is normalised: the case is ignored and a region suffix is dropped, so
    /// `DE`, `de` and `de-DE` all select German. A locale that is not embedded falls
    /// back to English, and a file at `data_dir/locales/<locale>.toml` overrides the
    /// embedded entries for that locale. Keys the file does not define keep the text
    /// of the embedded table for that locale. A malformed file is reported and
    /// ignored.
    #[must_use]
    pub fn load(locale: &str, data_dir: &Path) -> Self {
        let id = normalise_locale(locale);
        let mut table = embedded(&id).table.clone();
        let path = data_dir.join("locales").join(format!("{id}.toml"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            for (key, value) in parse_locale_file(&text, &path) {
                table.insert(key, value);
            }
        }
        Self { table }
    }

    /// Returns the text of `id` in this table.
    ///
    /// A string the table does not define falls back to the embedded English text.
    #[must_use]
    pub fn lookup(&self, id: StringId) -> &str {
        self.table
            .get(&id)
            .map_or_else(|| english_value(id), String::as_str)
    }

    /// Returns the text of `id` with its `{name}` placeholders replaced by `args`.
    ///
    /// A placeholder without a matching argument is left in place.
    #[must_use]
    pub fn format(&self, id: StringId, args: &[(&str, &str)]) -> String {
        format_placeholders(self.lookup(id), args)
    }
}

impl Default for Strings {
    fn default() -> Self {
        Self {
            table: english().table.clone(),
        }
    }
}

/// The table the interface renders with.
///
/// It is the English table until [`install`] replaces it.
static ACTIVE: OnceLock<Strings> = OnceLock::new();

/// Installs `table` as the table the interface renders with.
///
/// The first installation wins; later calls are ignored.
pub fn install(table: Strings) {
    let _ = ACTIVE.set(table);
}

/// The table the interface renders with.
fn active() -> &'static Strings {
    ACTIVE.get().unwrap_or_else(english)
}

/// Returns the text of `id` in the installed table.
#[must_use]
pub fn current(id: StringId) -> &'static str {
    active().lookup(id)
}

/// Returns the text of `id` in the installed table with its `{name}` placeholders
/// replaced by `args`.
#[must_use]
pub fn current_format(id: StringId, args: &[(&str, &str)]) -> String {
    format_placeholders(current(id), args)
}

/// The embedded English table.
fn english() -> &'static Strings {
    static ENGLISH: LazyLock<Strings> = LazyLock::new(|| Strings {
        table: parse_toml(ENGLISH_TOML),
    });
    &ENGLISH
}

/// The embedded table for `locale`, or English for a locale that is not embedded.
fn embedded(locale: &str) -> &'static Strings {
    static GERMAN: LazyLock<Strings> = LazyLock::new(|| Strings {
        table: parse_toml(GERMAN_TOML),
    });
    match locale {
        "de" => &GERMAN,
        _ => english(),
    }
}

/// The English text of `id`.
fn english_value(id: StringId) -> &'static str {
    english().table.get(&id).map_or("", String::as_str)
}

/// Parses a locale file into the strings it defines.
///
/// A malformed file is reported and yields no strings, so the embedded table
/// stays in place.
fn parse_locale_file(text: &str, path: &Path) -> BTreeMap<StringId, String> {
    match toml::from_str::<BTreeMap<String, String>>(text) {
        Ok(raw) => raw
            .into_iter()
            .filter_map(|(key, value)| StringId::from_key(&key).map(|id| (id, value)))
            .collect(),
        Err(err) => {
            eprintln!(
                "winamp-rs: the locale file {} is malformed: {err}",
                path.display()
            );
            BTreeMap::new()
        }
    }
}

/// Parses an embedded table into the strings it defines.
fn parse_toml(text: &str) -> BTreeMap<StringId, String> {
    let raw: BTreeMap<String, String> = toml::from_str(text).unwrap_or_default();
    raw.into_iter()
        .filter_map(|(key, value)| StringId::from_key(&key).map(|id| (id, value)))
        .collect()
}

/// Normalises a locale tag: lower case, and without the region suffix.
fn normalise_locale(locale: &str) -> String {
    let lower = locale.trim().to_ascii_lowercase().replace('_', "-");
    let language = lower.split('-').next().unwrap_or_default();
    if language.is_empty() {
        "en".to_owned()
    } else {
        language.to_owned()
    }
}

/// Replaces the `{name}` placeholders of `text` with `args`.
fn format_placeholders(text: &str, args: &[(&str, &str)]) -> String {
    let mut out = text.to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}
