//! Tests for the localised string table.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use wa_ui::strings::{StringId, Strings};

/// A directory with no locale files in it.
///
/// Every call returns a directory of its own, so the tests can run in parallel.
fn empty_dir() -> std::path::PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "wa-ui-strings-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("can create the test directory");
    dir
}

/// Writes `text` as the locale file for `locale` in `dir`.
fn write_locale(dir: &Path, locale: &str, text: &str) {
    let locales = dir.join("locales");
    fs::create_dir_all(&locales).expect("can create the locales directory");
    fs::write(locales.join(format!("{locale}.toml")), text).expect("can write the locale file");
}

#[test]
fn english_entries_are_not_empty() {
    let strings = Strings::load("en", &empty_dir());
    for id in StringId::ALL {
        assert_ne!(strings.lookup(*id), "", "{} has no English text", id.key());
    }
}

#[test]
fn german_table_differs_from_english() {
    let strings = Strings::load("de", &empty_dir());
    let english = Strings::load("en", &empty_dir());
    let differs = StringId::ALL
        .iter()
        .any(|id| strings.lookup(*id) != english.lookup(*id));
    assert!(differs, "the German table is the English table");
    for id in StringId::ALL {
        assert_ne!(strings.lookup(*id), "", "{} has no German text", id.key());
    }
}

#[test]
fn unknown_locale_falls_back_to_english() {
    let strings = Strings::load("xx", &empty_dir());
    let english = Strings::load("en", &empty_dir());
    for id in StringId::ALL {
        assert_eq!(strings.lookup(*id), english.lookup(*id));
    }
}

#[test]
fn missing_locale_file_falls_back_to_english() {
    let dir = empty_dir();
    let strings = Strings::load("en", &dir);
    let english = Strings::load("en", &empty_dir());
    for id in StringId::ALL {
        assert_eq!(strings.lookup(*id), english.lookup(*id));
    }
}

#[test]
fn locale_file_overrides_the_embedded_table() {
    let dir = empty_dir();
    write_locale(&dir, "en", "playlist_title = \"Trackliste\"\n");
    let strings = Strings::load("en", &dir);
    assert_eq!(strings.lookup(StringId::PlaylistTitle), "Trackliste");
    // Keys the file does not define keep their English text.
    assert_eq!(
        strings.lookup(StringId::PlaylistTrackCount),
        "{count} tracks"
    );
}

#[test]
fn locale_file_can_introduce_a_new_locale() {
    let dir = empty_dir();
    write_locale(&dir, "fr", "playlist_title = \"Liste de lecture\"\n");
    let strings = Strings::load("fr", &dir);
    assert_eq!(strings.lookup(StringId::PlaylistTitle), "Liste de lecture");
    assert_eq!(
        strings.lookup(StringId::EqualizerTitle),
        Strings::load("en", &empty_dir()).lookup(StringId::EqualizerTitle)
    );
}

#[test]
fn locale_tags_are_normalised() {
    let dir = empty_dir();
    let german = Strings::load("de", &dir);
    assert_eq!(
        Strings::load("DE", &dir).lookup(StringId::PlaylistTitle),
        german.lookup(StringId::PlaylistTitle)
    );
    assert_eq!(
        Strings::load("de-DE", &dir).lookup(StringId::PlaylistTitle),
        german.lookup(StringId::PlaylistTitle)
    );
}

#[test]
fn placeholders_are_filled_in() {
    let strings = Strings::load("en", &empty_dir());
    assert_eq!(
        strings.format(StringId::PlaylistTrackCount, &[("count", "3")]),
        "3 tracks"
    );
    assert_eq!(
        strings.format(
            StringId::MainInfoFormat,
            &[("bitrate", "320"), ("rate", "44")]
        ),
        "320 kbps  44 kHz"
    );
}

#[test]
fn the_menu_labels_exist() {
    let strings = Strings::load("en", &empty_dir());
    for id in StringId::ALL
        .iter()
        .filter(|id| id.key().starts_with("menu_"))
    {
        assert_ne!(strings.lookup(*id), "", "{} has no English text", id.key());
    }
}
