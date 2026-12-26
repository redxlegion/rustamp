//! Errors produced by the audio engine and by output backends.

use thiserror::Error;
use wa_codec::CodecError;

/// Failure of an output backend.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OutputError {
    /// No output device is available.
    #[error("no audio output device is available")]
    NoDevice,

    /// The configured device could not be found.
    #[error("audio output device {0:?} was not found")]
    DeviceNotFound(String),

    /// The device cannot play the requested format.
    #[error("the audio device cannot play {sample_rate} Hz / {channels} channels in 32-bit float")]
    UnsupportedFormat {
        /// Requested sample rate in hertz.
        sample_rate: u32,
        /// Requested channel count.
        channels: u16,
    },

    /// The backend reported a stream failure.
    #[error("audio output stream failed: {0}")]
    Stream(String),
}

/// Failure inside the audio engine.
#[derive(Debug, Error)]
pub enum AudioError {
    /// An output backend failed.
    #[error(transparent)]
    Output(#[from] OutputError),

    /// A decoder failed.
    #[error(transparent)]
    Codec(#[from] CodecError),

    /// The source and output channel counts cannot be converted.
    #[error("cannot convert {source_channels} channels to {output_channels} channels")]
    UnsupportedChannelMix {
        /// Channels produced by the decoder.
        source_channels: u16,
        /// Channels expected by the output device.
        output_channels: u16,
    },

    /// The resampler could not be created or could not process audio.
    #[error("resampling failed: {0}")]
    Resample(String),

    /// The engine configuration is unusable.
    #[error("invalid audio engine configuration: {0}")]
    Config(String),

    /// The requested playback speed is outside the supported 0.5×–2.0× range.
    #[error("playback speed {speed} is outside the supported range 0.5..=2.0")]
    Speed {
        /// The rejected speed.
        speed: f32,
    },

    /// The engine thread has stopped.
    #[error("the audio engine has stopped")]
    Stopped,
}

#[cfg(test)]
mod tests {
    use super::{AudioError, OutputError};

    #[test]
    fn output_errors_convert_into_engine_errors() {
        let err: AudioError = OutputError::NoDevice.into();
        assert!(err.to_string().contains("no audio output device"));

        let err = AudioError::UnsupportedChannelMix {
            source_channels: 5,
            output_channels: 2,
        };
        assert!(err.to_string().contains("5 channels"));
    }
}
