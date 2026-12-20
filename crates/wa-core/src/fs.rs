//! File-system helpers shared by the playlist system and the media library.

use std::fs;
use std::path::{Path, PathBuf};

/// Extensions the player treats as audio files.
///
/// The list covers every format the decoder stack can play plus the formats the library
/// indexes for metadata even when playback is unavailable.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "aac", "aif", "aiff", "ape", "flac", "m4a", "m4b", "mp3", "mp4", "mpc", "oga", "ogg", "opus",
    "wav", "wave", "wv",
];

/// Collects files below `directory` whose extension matches one of `extensions`.
///
/// Matching is case-insensitive. Results are sorted, so callers get a stable order.
///
/// # Errors
///
/// Returns an error when a directory cannot be read.
pub fn scan_files(
    directory: &Path,
    recursive: bool,
    extensions: &[&str],
) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_path_buf()];

    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                if recursive {
                    pending.push(path);
                }
                continue;
            }

            let matches = path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extensions
                        .iter()
                        .any(|wanted| extension.eq_ignore_ascii_case(wanted))
                });
            if matches {
                found.push(path);
            }
        }
    }

    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{AUDIO_EXTENSIONS, scan_files};
    use std::fs;

    #[test]
    fn scanning_finds_files_by_extension() {
        let dir = tempfile::tempdir().expect("temp dir");
        let nested = dir.path().join("nested");
        fs::create_dir(&nested).expect("create dir");
        fs::write(dir.path().join("a.flac"), b"").expect("write");
        fs::write(dir.path().join("b.txt"), b"").expect("write");
        fs::write(nested.join("c.FLAC"), b"").expect("write");

        let flat = scan_files(dir.path(), false, &["flac"]).expect("scan");
        assert_eq!(flat.len(), 1, "{flat:?}");

        let deep = scan_files(dir.path(), true, &["flac"]).expect("scan");
        assert_eq!(deep.len(), 2, "{deep:?}");
        assert!(deep.windows(2).all(|pair| pair[0] <= pair[1]), "not sorted");
    }

    #[test]
    fn scanning_a_missing_directory_is_an_error() {
        assert!(
            scan_files(
                std::path::Path::new("/definitely/not/here"),
                true,
                &["flac"]
            )
            .is_err()
        );
    }

    #[test]
    fn the_audio_extension_list_is_sorted_and_lowercase() {
        let mut sorted = AUDIO_EXTENSIONS.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, AUDIO_EXTENSIONS);
        // Extensions may contain digits (`m4a`), so only uppercase letters are rejected.
        assert!(
            AUDIO_EXTENSIONS
                .iter()
                .all(|extension| extension.chars().all(|c| !c.is_ascii_uppercase()))
        );
    }
}
