//! The in-memory playlist model and its operations.

use crate::error::PlaylistError;
use std::path::{Path, PathBuf};
use wa_core::{IdGen, PlaylistId, TrackId};

/// One playlist entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Identifier, unique within the process.
    pub id: TrackId,
    /// Location of the audio file.
    pub path: PathBuf,
    /// Display title, when the playlist provides one.
    pub title: Option<String>,
    /// Duration in milliseconds, when the playlist provides one.
    pub length_ms: Option<u64>,
}

/// Sort keys supported by [`Playlist::sort_by`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// Sort by display title, falling back to the file name.
    Title,
    /// Sort by full path.
    Path,
    /// Sort by directory, then file name.
    Directory,
}

/// An ordered list of tracks.
///
/// Every operation preserves the invariant that identifiers are unique and that entries
/// are addressable by index; removing an entry never renumbers the others.
///
/// The playlist is deliberately not `Clone`: identifiers must stay unique across the
/// process, so a copy would have to mint new ones.
#[derive(Debug)]
pub struct Playlist {
    id: PlaylistId,
    entries: Vec<Entry>,
    ids: IdGen,
}

impl Playlist {
    /// Creates an empty playlist with a fresh identifier.
    pub fn new() -> Self {
        Self {
            id: PlaylistId::new(0),
            entries: Vec::new(),
            ids: IdGen::new(),
        }
    }

    /// Returns the playlist identifier.
    pub const fn id(&self) -> PlaylistId {
        self.id
    }

    /// Returns the number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the playlist holds no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the entry at `index`.
    pub fn get(&self, index: usize) -> Option<&Entry> {
        self.entries.get(index)
    }

    /// Returns the index of the entry with `id`.
    pub fn index_of(&self, id: TrackId) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    /// Iterates over the entries in order.
    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    /// Appends `path` and returns the new entry's identifier.
    pub fn push(&mut self, path: impl Into<PathBuf>) -> TrackId {
        let id = self.ids.next_track();
        self.entries.push(Entry {
            id,
            path: path.into(),
            title: None,
            length_ms: None,
        });
        id
    }

    /// Appends a fully described entry and returns its identifier.
    pub fn push_entry(
        &mut self,
        path: impl Into<PathBuf>,
        title: Option<String>,
        length_ms: Option<u64>,
    ) -> TrackId {
        let id = self.ids.next_track();
        self.entries.push(Entry {
            id,
            path: path.into(),
            title,
            length_ms,
        });
        id
    }

    /// Inserts `path` at `index`.
    ///
    /// # Errors
    ///
    /// Returns [`PlaylistError::IndexOutOfRange`] when `index` exceeds the length.
    pub fn insert(
        &mut self,
        index: usize,
        path: impl Into<PathBuf>,
    ) -> Result<TrackId, PlaylistError> {
        if index > self.entries.len() {
            return Err(PlaylistError::IndexOutOfRange {
                index,
                length: self.entries.len(),
            });
        }

        let id = self.ids.next_track();
        self.entries.insert(
            index,
            Entry {
                id,
                path: path.into(),
                title: None,
                length_ms: None,
            },
        );
        Ok(id)
    }

    /// Removes the entry at `index` and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`PlaylistError::IndexOutOfRange`] when `index` is out of range.
    pub fn remove(&mut self, index: usize) -> Result<Entry, PlaylistError> {
        if index >= self.entries.len() {
            return Err(PlaylistError::IndexOutOfRange {
                index,
                length: self.entries.len(),
            });
        }
        Ok(self.entries.remove(index))
    }

    /// Moves the entry at `from` to `to`.
    ///
    /// # Errors
    ///
    /// Returns [`PlaylistError::IndexOutOfRange`] when either index is out of range.
    pub fn move_entry(&mut self, from: usize, to: usize) -> Result<(), PlaylistError> {
        let length = self.entries.len();
        if from >= length {
            return Err(PlaylistError::IndexOutOfRange {
                index: from,
                length,
            });
        }
        if to >= length {
            return Err(PlaylistError::IndexOutOfRange { index: to, length });
        }

        let entry = self.entries.remove(from);
        self.entries.insert(to, entry);
        Ok(())
    }

    /// Removes every entry.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Sorts the entries in place.
    ///
    /// The sort is stable, so entries that compare equal keep their relative order.
    pub fn sort_by(&mut self, key: SortKey) {
        match key {
            SortKey::Title => self.entries.sort_by_cached_key(display_title),
            SortKey::Path => self.entries.sort_by(|a, b| a.path.cmp(&b.path)),
            SortKey::Directory => self.entries.sort_by(|a, b| {
                let a_dir = a.path.parent().unwrap_or(Path::new(""));
                let b_dir = b.path.parent().unwrap_or(Path::new(""));
                a_dir.cmp(b_dir).then_with(|| a.path.cmp(&b.path))
            }),
        }
    }

    /// Reverses the order of the entries.
    pub fn reverse(&mut self) {
        self.entries.reverse();
    }

    /// Shuffles the entries deterministically for a given seed.
    ///
    /// The same seed always produces the same order, which keeps tests reproducible.
    pub fn shuffle(&mut self, seed: u64) {
        let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
        for index in (1..self.entries.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let span = index as u64 + 1;
            // The modulus is always smaller than `index + 1`, so the fallback never applies
            // on platforms where `usize` is at least as wide as the index.
            let target = usize::try_from(state % span).unwrap_or(index);
            self.entries.swap(index, target);
        }
    }
}

impl Default for Playlist {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the text used to sort and display an entry.
fn display_title(entry: &Entry) -> String {
    entry.title.clone().unwrap_or_else(|| {
        entry
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::{Playlist, SortKey};
    use crate::error::PlaylistError;
    use std::path::PathBuf;

    fn paths(playlist: &Playlist) -> Vec<PathBuf> {
        playlist.iter().map(|entry| entry.path.clone()).collect()
    }

    #[test]
    fn pushing_and_removing_keeps_identifiers_unique() {
        let mut playlist = Playlist::new();
        let first = playlist.push("a.flac");
        let second = playlist.push("b.flac");

        assert_eq!(playlist.len(), 2);
        assert_ne!(first, second);
        assert_eq!(playlist.index_of(second), Some(1));

        let removed = playlist.remove(0).expect("remove");
        assert_eq!(removed.id, first);
        assert_eq!(playlist.index_of(first), None);
        assert_eq!(playlist.index_of(second), Some(0));
    }

    #[test]
    fn out_of_range_indices_are_rejected() {
        let mut playlist = Playlist::new();
        playlist.push("a.flac");

        assert!(matches!(
            playlist.remove(1),
            Err(PlaylistError::IndexOutOfRange {
                index: 1,
                length: 1
            })
        ));
        assert!(matches!(
            playlist.insert(2, "b.flac"),
            Err(PlaylistError::IndexOutOfRange {
                index: 2,
                length: 1
            })
        ));
        assert!(matches!(
            playlist.move_entry(0, 5),
            Err(PlaylistError::IndexOutOfRange {
                index: 5,
                length: 1
            })
        ));
        assert_eq!(playlist.len(), 1);
    }

    #[test]
    fn inserting_at_the_end_appends() {
        let mut playlist = Playlist::new();
        playlist.push("a.flac");
        playlist.insert(1, "b.flac").expect("insert");

        assert_eq!(
            paths(&playlist),
            vec![PathBuf::from("a.flac"), PathBuf::from("b.flac")]
        );
    }

    #[test]
    fn moving_reorders_without_losing_entries() {
        let mut playlist = Playlist::new();
        for name in ["a", "b", "c"] {
            playlist.push(format!("{name}.flac"));
        }

        playlist.move_entry(0, 2).expect("move");

        assert_eq!(
            paths(&playlist),
            vec![
                PathBuf::from("b.flac"),
                PathBuf::from("c.flac"),
                PathBuf::from("a.flac")
            ]
        );
    }

    #[test]
    fn sorting_is_stable_and_uses_titles() {
        let mut playlist = Playlist::new();
        playlist.push_entry("z.flac", Some("Beta".to_owned()), None);
        playlist.push_entry("a.flac", Some("Alpha".to_owned()), None);
        playlist.push_entry("m.flac", None, None);

        playlist.sort_by(SortKey::Title);

        let titles: Vec<String> = playlist
            .iter()
            .map(|entry| entry.title.clone().unwrap_or_else(|| "m.flac".to_owned()))
            .collect();
        assert_eq!(titles, vec!["Alpha", "Beta", "m.flac"]);
    }

    #[test]
    fn reverse_reverses_the_order() {
        let mut playlist = Playlist::new();
        for index in 0..8 {
            playlist.push(format!("{index}.flac"));
        }

        playlist.reverse();

        assert_eq!(
            playlist.get(0).expect("entry").path,
            PathBuf::from("7.flac")
        );
        assert_eq!(
            playlist.get(7).expect("entry").path,
            PathBuf::from("0.flac")
        );
    }

    #[test]
    fn shuffle_is_deterministic_for_a_seed() {
        let mut first = Playlist::new();
        let mut second = Playlist::new();
        for index in 0..8 {
            first.push(format!("{index}.flac"));
            second.push(format!("{index}.flac"));
        }
        let original = paths(&first);

        first.shuffle(42);
        second.shuffle(42);

        assert_eq!(first.len(), 8);
        assert_eq!(
            paths(&first),
            paths(&second),
            "the same seed must reorder equally"
        );
        assert_ne!(paths(&first), original, "shuffle must reorder");
    }

    #[test]
    fn clearing_empties_the_playlist() {
        let mut playlist = Playlist::new();
        playlist.push("a.flac");
        playlist.clear();

        assert!(playlist.is_empty());
        assert_eq!(playlist.get(0), None);
    }
}
