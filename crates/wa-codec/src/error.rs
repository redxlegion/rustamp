//! Errors produced while opening, decoding or seeking a stream.

use std::path::{Path, PathBuf};
use thiserror::Error;

/// Failure to open, decode or seek an audio stream.
///
/// Every variant names the file it refers to, so callers can report the failure without
/// tracking the path separately.
#[derive(Debug, Error)]
pub enum CodecError {
    /// The file could not be opened.
    #[error("cannot open {path}: {source}")]
    Open {
        /// File that could not be opened.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The file uses a container or codec this build cannot decode.
    #[error("{path} cannot be played: {reason}")]
    Unsupported {
        /// File that could not be decoded.
        path: PathBuf,
        /// Why the format is not supported.
        reason: String,
    },

    /// The container holds no decodable audio track.
    #[error("{path} contains no decodable audio track")]
    NoAudioTrack {
        /// File without an audio track.
        path: PathBuf,
    },

    /// The stream contained malformed data.
    #[error("{path} is malformed: {reason}")]
    Malformed {
        /// File that could not be decoded.
        path: PathBuf,
        /// Description of the failure.
        reason: String,
    },

    /// The stream could not be seeked.
    #[error("cannot seek in {path}: {reason}")]
    Seek {
        /// File that could not be seeked.
        path: PathBuf,
        /// Description of the failure.
        reason: String,
    },

    /// Reading the stream failed.
    #[error("error reading {path}: {source}")]
    Io {
        /// File that could not be read.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

impl CodecError {
    /// Returns the file this error refers to.
    pub fn path(&self) -> &Path {
        match self {
            Self::Open { path, .. }
            | Self::Unsupported { path, .. }
            | Self::NoAudioTrack { path }
            | Self::Malformed { path, .. }
            | Self::Seek { path, .. }
            | Self::Io { path, .. } => path,
        }
    }

    /// Returns `true` when the failure means the format is not supported at all, as
    /// opposed to the file being broken.
    pub const fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported { .. } | Self::NoAudioTrack { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::CodecError;
    use std::path::PathBuf;

    #[test]
    fn errors_expose_their_path_and_kind() {
        let path = PathBuf::from("/tmp/a.flac");
        let err = CodecError::Unsupported {
            path: path.clone(),
            reason: "no decoder".to_owned(),
        };
        assert_eq!(err.path(), path);
        assert!(err.is_unsupported());
        assert!(err.to_string().contains("cannot be played"));

        let err = CodecError::Malformed {
            path: path.clone(),
            reason: "bad header".to_owned(),
        };
        assert_eq!(err.path(), path);
        assert!(!err.is_unsupported());
    }
}
