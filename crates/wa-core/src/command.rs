//! Commands accepted by the player core.

use crate::gain::{Pan, Volume};
use crate::ids::TrackId;
use std::time::Duration;

/// A request sent to the player core.
///
/// Commands are values: the sender does not wait for a reply, and the resulting state
/// change is observed through [`crate::PlayerEvent`]s. This keeps the user interface and
/// the command-line front end on the same path as the audio engine.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerCommand {
    /// Start or resume playback of the current track.
    Play,
    /// Pause playback, keeping the current position.
    Pause,
    /// Stop playback and unload the current track.
    Stop,
    /// Seek the current track to `position`.
    Seek {
        /// Target position within the track.
        position: Duration,
    },
    /// Advance to the next track.
    Next,
    /// Return to the previous track.
    Previous,
    /// Start playing a specific track.
    PlayTrack {
        /// Track to play.
        track: TrackId,
    },
    /// Set the output volume.
    SetVolume {
        /// Requested volume.
        volume: Volume,
    },
    /// Set the stereo balance.
    SetPan {
        /// Requested balance.
        pan: Pan,
    },
}

#[cfg(test)]
mod tests {
    use super::PlayerCommand;
    use crate::gain::{Pan, Volume};
    use crate::ids::TrackId;
    use std::time::Duration;

    #[test]
    fn commands_compare_by_value() {
        assert_eq!(PlayerCommand::Play, PlayerCommand::Play);
        assert_ne!(PlayerCommand::Play, PlayerCommand::Pause);
        assert_eq!(
            PlayerCommand::Seek {
                position: Duration::from_secs(1)
            },
            PlayerCommand::Seek {
                position: Duration::from_secs(1)
            }
        );
        assert_ne!(
            PlayerCommand::SetVolume {
                volume: Volume::UNITY
            },
            PlayerCommand::SetVolume {
                volume: Volume::SILENT
            }
        );
        assert_ne!(
            PlayerCommand::SetPan { pan: Pan::CENTER },
            PlayerCommand::SetPan { pan: Pan::new(0.5) }
        );
        assert_eq!(
            PlayerCommand::PlayTrack {
                track: TrackId::new(4)
            },
            PlayerCommand::PlayTrack {
                track: TrackId::new(4)
            }
        );
    }
}
