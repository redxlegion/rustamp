//! Stable identifiers for tracks and playlists.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

/// Identifier of a track within a playlist or the media library.
///
/// Identifiers are opaque: callers must not derive ordering or structure from the raw
/// value, and must not assume they are stable across process restarts.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct TrackId(u64);

impl TrackId {
    /// Creates an identifier from a raw value.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw value.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for TrackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "track#{}", self.0)
    }
}

/// Identifier of a playlist.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct PlaylistId(u64);

impl PlaylistId {
    /// Creates an identifier from a raw value.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw value.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PlaylistId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "playlist#{}", self.0)
    }
}

/// Thread-safe generator of unique identifiers.
///
/// A single generator is shared by the subsystems that mint identifiers, so ids are
/// unique within a process without coordination between them.
#[derive(Debug)]
pub struct IdGen {
    next: AtomicU64,
}

impl IdGen {
    /// Creates a generator whose first identifier is `1`.
    pub const fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }

    /// Returns the next unused track identifier.
    pub fn next_track(&self) -> TrackId {
        TrackId(self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Returns the next unused playlist identifier.
    pub fn next_playlist(&self) -> PlaylistId {
        PlaylistId(self.next.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for IdGen {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{IdGen, PlaylistId, TrackId};
    use std::collections::HashSet;
    use std::sync::Arc;

    #[test]
    fn identifiers_round_trip_through_their_raw_value() {
        assert_eq!(TrackId::new(7).get(), 7);
        assert_eq!(PlaylistId::new(9).get(), 9);
    }

    #[test]
    fn display_distinguishes_the_identifier_kind() {
        assert_eq!(TrackId::new(3).to_string(), "track#3");
        assert_eq!(PlaylistId::new(3).to_string(), "playlist#3");
    }

    #[test]
    fn identifiers_serialize_as_plain_integers() {
        let json = serde_json::to_string(&TrackId::new(42)).expect("serialize");
        assert_eq!(json, "42");
    }

    #[test]
    fn generator_never_repeats_an_identifier() {
        let ids = IdGen::new();
        let generated: HashSet<u64> = (0..1000).map(|_| ids.next_track().get()).collect();
        assert_eq!(generated.len(), 1000);
    }

    #[test]
    fn generator_is_unique_across_threads() {
        let ids = Arc::new(IdGen::new());
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let ids = Arc::clone(&ids);
                std::thread::spawn(move || {
                    (0..500).map(|_| ids.next_track().get()).collect::<Vec<_>>()
                })
            })
            .collect();

        let generated: HashSet<u64> = handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("thread panicked"))
            .collect();

        assert_eq!(generated.len(), 4000);
    }
}
