//! HTTP media sources for streaming playback.
//!
//! The crate provides [`HttpSource`], a symphonia [`MediaSource`] that reads over HTTP,
//! and [`probe`], which decides whether a URL serves a seekable file or a live stream.

#![forbid(unsafe_code)]

mod source;

pub use source::{
    CHUNK_BYTES, CONNECT_TIMEOUT, HttpError, HttpSource, MAX_RECONNECT_ATTEMPTS, MAX_REDIRECTS,
    READ_TIMEOUT, StreamKind, probe,
};
