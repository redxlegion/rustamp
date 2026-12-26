//! Events emitted by the player core.

use crate::gain::{Pan, Volume};
use crate::ids::TrackId;
use crate::state::PlaybackState;
use std::time::Duration;

/// A notification published by the player core.
///
/// Events describe what happened; they never carry a reply channel. Consumers that need
/// to act on a change (user interface, command-line front end, plugins) subscribe to the
/// event stream.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    /// The transport state changed.
    StateChanged {
        /// New transport state.
        state: PlaybackState,
    },
    /// A track started playing.
    TrackStarted {
        /// Track that started.
        track: TrackId,
    },
    /// A track reached its end.
    TrackEnded {
        /// Track that finished.
        track: TrackId,
    },
    /// The playback position advanced.
    Position {
        /// Current position within the track.
        position: Duration,
    },
    /// The output volume changed.
    VolumeChanged {
        /// New volume.
        volume: Volume,
    },
    /// The stereo balance changed.
    PanChanged {
        /// New balance.
        pan: Pan,
    },
    /// The output device ran out of audio.
    Underrun {
        /// Number of frames of silence that were inserted.
        frames: u64,
    },
    /// The output device was lost.
    DeviceLost {
        /// Human-readable reason reported by the backend.
        reason: String,
    },
    /// The output device recovered after a failure.
    DeviceRecovered {
        /// Human-readable reason for the failure that was recovered from.
        reason: String,
    },
    /// A playback error occurred.
    Error {
        /// Human-readable description of the failure.
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::PlayerEvent;
    use crate::gain::Volume;
    use crate::ids::TrackId;
    use crate::state::PlaybackState;
    use std::time::Duration;

    #[test]
    fn events_compare_by_value() {
        assert_eq!(
            PlayerEvent::StateChanged {
                state: PlaybackState::Playing
            },
            PlayerEvent::StateChanged {
                state: PlaybackState::Playing
            }
        );
        assert_ne!(
            PlayerEvent::TrackStarted {
                track: TrackId::new(1)
            },
            PlayerEvent::TrackEnded {
                track: TrackId::new(1)
            }
        );
        assert_eq!(
            PlayerEvent::Position {
                position: Duration::from_millis(250)
            },
            PlayerEvent::Position {
                position: Duration::from_millis(250)
            }
        );
        assert_eq!(
            PlayerEvent::VolumeChanged {
                volume: Volume::UNITY
            },
            PlayerEvent::VolumeChanged {
                volume: Volume::UNITY
            }
        );
        assert_ne!(
            PlayerEvent::Error {
                message: "a".to_owned()
            },
            PlayerEvent::Error {
                message: "b".to_owned()
            }
        );
    }
}
