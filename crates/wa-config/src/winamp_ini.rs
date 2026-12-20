//! Import of upstream `winamp.ini` settings.
//!
//! The upstream client stores its settings in an INI file whose main section is `Winamp`
//! (`Src/Winamp/Main.h` defines `app_name[] = "Winamp"`, and `Config.cpp` reads keys such
//! as `volume`, `pan`, `shuffle` and `repeat` from it). Only the keys this application
//! models are mapped; **everything else is preserved** under a `legacy` table so an
//! import never destroys settings it does not understand.
//!
//! Mapped keys:
//!
//! | INI key (section `Winamp`) | Meaning upstream | Mapped to |
//! |---|---|---|
//! | `volume` | 0–255 | `audio.volume` |
//! | `pan` | −128–128 | `audio.pan` |
//! | `replaygain_preamp` | decibels × 1000 | `playback.replay_gain_preamp_db` |

use crate::io::{ConfigError, ConfigFile};
use std::fs;
use std::path::Path;

/// Section the upstream client writes its main settings to.
pub const WINAMP_SECTION: &str = "Winamp";

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Keys that were mapped into the configuration, as `section.key`.
    pub mapped: Vec<String>,
    /// Keys that were preserved without being mapped.
    pub preserved: usize,
}

/// Imports `path` into `config`.
///
/// # Errors
///
/// Returns an error when the file cannot be read or is not valid UTF-8.
pub fn import(path: &Path, config: &mut ConfigFile) -> Result<ImportReport, ConfigError> {
    let bytes = fs::read(path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let text = String::from_utf8(bytes).map_err(|err| ConfigError::Invalid {
        path: path.to_path_buf(),
        reason: format!("the file is not valid UTF-8 ({err})"),
    })?;

    Ok(import_text(&text, config))
}

/// Imports INI content that has already been read.
pub fn import_text(text: &str, config: &mut ConfigFile) -> ImportReport {
    let mut report = ImportReport::default();
    let mut legacy = toml::Table::new();

    for (section, key, value) in parse(text) {
        let name = format!("{section}.{key}");

        if section == WINAMP_SECTION {
            match key.as_str() {
                "volume" => {
                    if let Some(volume) = parse_winamp_volume(&value) {
                        config.config_mut().audio.volume = volume;
                        report.mapped.push(name);
                        continue;
                    }
                }
                "pan" => {
                    if let Some(pan) = parse_winamp_pan(&value) {
                        config.config_mut().audio.pan = pan;
                        report.mapped.push(name);
                        continue;
                    }
                }
                "replaygain_preamp" => {
                    if let Ok(raw) = value.trim().parse::<i64>() {
                        // Upstream stores decibels multiplied by 1000.
                        #[allow(clippy::cast_precision_loss)]
                        let decibels = raw as f32 / 1_000.0;
                        config.config_mut().playback.replay_gain_preamp_db = decibels;
                        report.mapped.push(name);
                        continue;
                    }
                }
                _ => {}
            }
        }

        let table = legacy
            .entry(section)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(table) = table {
            table.insert(key, toml::Value::String(value));
        }
        report.preserved += 1;
    }

    if !legacy.is_empty() {
        config.merge_unknown("legacy", legacy);
    }

    report
}

/// Parses INI content into `(section, key, value)` triples in file order.
fn parse(text: &str) -> Vec<(String, String, String)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut section = String::new();
    let mut entries = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }

        if let Some(rest) = line.strip_prefix('[')
            && let Some(name) = rest.strip_suffix(']')
        {
            section.clear();
            section.push_str(name.trim());
            continue;
        }

        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                entries.push((section.clone(), key.to_owned(), value.trim().to_owned()));
            }
        }
    }

    entries
}

fn parse_winamp_volume(value: &str) -> Option<wa_core::Volume> {
    let raw: i64 = value.trim().parse().ok()?;
    let clamped = raw.clamp(0, 255);
    u8::try_from(clamped).ok().map(wa_core::Volume::from_winamp)
}

fn parse_winamp_pan(value: &str) -> Option<wa_core::Pan> {
    let raw: i64 = value.trim().parse().ok()?;
    let clamped = i16::try_from(raw.clamp(-128, 128)).ok()?;
    Some(wa_core::Pan::from_winamp(clamped))
}

#[cfg(test)]
mod tests {
    use super::{ImportReport, WINAMP_SECTION, import_text};
    use crate::io::{ConfigError, ConfigFile, load, save};
    use std::fs;
    use wa_core::{Pan, Volume};

    const SAMPLE: &str = "\u{feff}; winamp settings\r\n\
[Winamp]\r\n\
volume=128\r\n\
pan=-64\r\n\
replaygain_preamp=6000\r\n\
shuffle=1\r\n\
repeat=0\r\n\
volume_text=not a number\r\n\
\r\n\
[Other]\r\n\
key=value\r\n";

    #[test]
    fn mapped_keys_are_applied() {
        let mut config = ConfigFile::new();

        let report = import_text(SAMPLE, &mut config);

        assert_eq!(config.config().audio.volume, Volume::from_winamp(128));
        assert_eq!(config.config().audio.pan, Pan::from_winamp(-64));
        assert!((config.config().playback.replay_gain_preamp_db - 6.0).abs() < 1e-6);
        assert_eq!(
            report.mapped,
            vec![
                format!("{WINAMP_SECTION}.volume"),
                format!("{WINAMP_SECTION}.pan"),
                format!("{WINAMP_SECTION}.replaygain_preamp"),
            ]
        );
    }

    #[test]
    fn unmapped_keys_are_preserved() {
        let mut config = ConfigFile::new();

        let report = import_text(SAMPLE, &mut config);

        assert_eq!(
            report.preserved, 4,
            "shuffle, repeat, volume_text and Other.key"
        );
        let text = config.to_toml_string().expect("render");
        // A table that only holds sub-tables is rendered as `[legacy.<section>]`.
        assert!(text.contains("[legacy.Winamp]"), "{text}");
        assert!(text.contains("shuffle = \"1\""), "{text}");
        assert!(text.contains("repeat = \"0\""), "{text}");
        assert!(text.contains("volume_text = \"not a number\""), "{text}");
        assert!(text.contains("[legacy.Other]"), "{text}");
        assert!(text.contains("key = \"value\""), "{text}");
        assert!(
            config.unknown_keys().contains(&"legacy".to_owned()),
            "the legacy table must be reported as unknown"
        );
    }

    #[test]
    fn preserved_keys_survive_a_save_and_reload() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");

        let mut config = ConfigFile::new();
        import_text(SAMPLE, &mut config);
        save(&path, &config).expect("save");

        let reloaded = load(&path).expect("load");
        let text = reloaded.file.to_toml_string().expect("render");

        assert!(text.contains("shuffle = \"1\""), "{text}");
        assert_eq!(
            reloaded.file.config().audio.volume,
            Volume::from_winamp(128)
        );
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let mut config = ConfigFile::new();

        import_text("[Winamp]\nvolume=9999\npan=-9999\n", &mut config);

        assert_eq!(config.config().audio.volume, Volume::UNITY);
        assert_eq!(config.config().audio.pan, Pan::from_winamp(-128));
    }

    #[test]
    fn unparsable_values_are_preserved_instead_of_guessed() {
        let mut config = ConfigFile::new();

        let report = import_text("[Winamp]\nvolume=loud\n", &mut config);

        assert_eq!(report.mapped.len(), 0, "{:?}", report.mapped);
        assert_eq!(report.preserved, 1);
        assert_eq!(config.config().audio.volume, Volume::UNITY);
    }

    #[test]
    fn an_empty_file_imports_nothing() {
        let mut config = ConfigFile::new();

        assert_eq!(import_text("", &mut config), ImportReport::default());
    }

    #[test]
    fn reading_a_missing_file_is_an_error() {
        let mut config = ConfigFile::new();

        let err = super::import(
            std::path::Path::new("/definitely/not/here.ini"),
            &mut config,
        )
        .expect_err("must fail");

        assert!(matches!(err, ConfigError::Read { .. }), "{err}");
    }

    #[test]
    fn non_utf8_content_is_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("winamp.ini");
        fs::write(&path, [0xff, 0xfe, 0x00]).expect("write");

        let mut config = ConfigFile::new();
        let err = super::import(&path, &mut config).expect_err("must fail");

        assert!(matches!(err, ConfigError::Invalid { .. }), "{err}");
    }
}
