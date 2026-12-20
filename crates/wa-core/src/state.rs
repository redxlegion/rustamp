//! Playback state of the player.

/// Transport state of the player core.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PlaybackState {
    /// No track is loaded.
    #[default]
    Stopped,
    /// A track is playing.
    Playing,
    /// A track is loaded and paused.
    Paused,
}

impl PlaybackState {
    /// Returns `true` when a track is loaded, whether playing or paused.
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Playing | Self::Paused)
    }
}

#[cfg(test)]
mod tests {
    use super::PlaybackState;

    #[test]
    fn default_state_is_stopped() {
        assert_eq!(PlaybackState::default(), PlaybackState::Stopped);
        assert!(!PlaybackState::Stopped.is_active());
        assert!(PlaybackState::Playing.is_active());
        assert!(PlaybackState::Paused.is_active());
    }
}
