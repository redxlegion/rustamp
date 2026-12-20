//! Errors produced when constructing or converting core types.

use std::fmt;

/// Errors produced by core type construction and conversion.
///
/// Every variant names the offending value so that callers can report it verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// The sample rate is outside the supported range.
    UnsupportedSampleRate {
        /// The rejected sample rate in hertz.
        sample_rate: u32,
    },
    /// The channel count is outside the supported range.
    UnsupportedChannelCount {
        /// The rejected channel count.
        channels: u16,
    },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSampleRate { sample_rate } => write!(
                f,
                "unsupported sample rate {sample_rate} Hz (supported: {}..={} Hz)",
                crate::pcm::MIN_SAMPLE_RATE,
                crate::pcm::MAX_SAMPLE_RATE
            ),
            Self::UnsupportedChannelCount { channels } => write!(
                f,
                "unsupported channel count {channels} (supported: 1..={})",
                crate::pcm::MAX_CHANNELS
            ),
        }
    }
}

impl std::error::Error for CoreError {}

#[cfg(test)]
mod tests {
    use super::CoreError;

    #[test]
    fn display_names_the_rejected_value_and_the_supported_range() {
        let rate = CoreError::UnsupportedSampleRate { sample_rate: 1 };
        let text = rate.to_string();
        assert!(text.contains("1 Hz"), "{text}");
        assert!(text.contains("8000"), "{text}");

        let channels = CoreError::UnsupportedChannelCount { channels: 0 };
        let text = channels.to_string();
        assert!(text.contains("count 0"), "{text}");
        assert!(text.contains("1..=8"), "{text}");
    }
}
