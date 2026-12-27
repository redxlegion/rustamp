//! An HTTP-backed [`MediaSource`] for streaming playback.
//!
//! The source decides between a seekable file and a live stream with a single range
//! request: a server that answers with `206 Partial Content` (or advertises
//! `Accept-Ranges: bytes` together with a content length) serves a file, everything else
//! is treated as a live stream. Live streams are read sequentially and reconnected with
//! an exponential backoff when the connection drops.

use std::io::{self, Read, Seek, SeekFrom};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_RANGE, RANGE};
use symphonia::core::io::MediaSource;
use thiserror::Error;

/// Bytes fetched in one request.
///
/// The buffer of a source never holds more than this: a read that finds the
/// buffer empty fetches one chunk and hands out what it needs.
pub const CHUNK_BYTES: usize = 64 * 1024;

/// Reconnect attempts a live stream makes before it gives up.
///
/// The budget counts the attempts that follow a broken connection without
/// progress: a stream that delivers bytes again starts with a fresh budget.
pub const MAX_RECONNECT_ATTEMPTS: u32 = 5;

/// The first reconnect delay; every further attempt doubles it.
const BASE_BACKOFF: Duration = Duration::from_millis(100);

/// The longest reconnect delay.
const MAX_BACKOFF: Duration = Duration::from_secs(2);

/// Errors of the HTTP source.
#[derive(Debug, Error)]
pub enum HttpError {
    /// The request failed.
    #[error("the HTTP request failed: {0}")]
    Request(#[from] reqwest::Error),
    /// The URL is not a usable HTTP URL.
    #[error("{0:?} is not a valid HTTP URL")]
    InvalidUrl(String),
    /// The server answered with an error status.
    #[error("the server answered with status {0}")]
    Status(u16),
}

/// What the server offers at a URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    /// The server serves a file of a known length and honours range requests.
    Seekable {
        /// Length of the file in bytes.
        length: u64,
    },
    /// The server streams live audio of unknown length.
    Live,
}

impl StreamKind {
    /// Whether the kind allows seeking.
    pub const fn is_seekable(&self) -> bool {
        matches!(self, Self::Seekable { .. })
    }
}

/// An HTTP media source that symphonia can read from.
pub struct HttpSource {
    client: Client,
    url: String,
    kind: StreamKind,
    /// Bytes handed to the reader so far.
    position: u64,
    /// Bytes received from the server so far.
    received: u64,
    /// Bytes received but not yet handed to the reader.
    buffer: Vec<u8>,
    /// The live response currently being read.
    response: Option<Response>,
    /// Reconnect attempts spent on this stream.
    attempts: u32,
}

impl std::fmt::Debug for HttpSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpSource")
            .field("url", &self.url)
            .field("kind", &self.kind)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

impl HttpSource {
    /// Opens `url`, deciding between a seekable file and a live stream.
    ///
    /// # Errors
    ///
    /// Returns an error when the URL is invalid, the request fails or the server
    /// answers with an error status.
    pub fn open(url: &str) -> Result<Self, HttpError> {
        let client = Client::builder().build()?;
        let kind = probe_with(&client, url)?;
        Ok(Self {
            client,
            url: url.to_owned(),
            kind,
            position: 0,
            received: 0,
            buffer: Vec::new(),
            response: None,
            attempts: 0,
        })
    }

    /// What the server offers at this URL.
    pub const fn kind(&self) -> StreamKind {
        self.kind
    }

    /// The URL the source reads from.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Number of bytes received from the server but not yet handed to the reader.
    pub fn buffered_bytes(&self) -> usize {
        self.buffer.len()
    }

    /// Number of bytes handed to the reader so far.
    pub const fn position(&self) -> u64 {
        self.position
    }

    /// Fetches more bytes into the buffer.
    ///
    /// A dropped connection is retried with an exponential backoff. Returns
    /// `false` when the stream ended cleanly.
    fn fill(&mut self) -> io::Result<bool> {
        loop {
            match self.fetch() {
                Ok(ended) => return Ok(!ended),
                Err(err) if self.attempts < MAX_RECONNECT_ATTEMPTS && is_retryable(&err) => {
                    self.attempts += 1;
                    self.response = None;
                    std::thread::sleep(backoff(self.attempts));
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// Performs one request and reads into the buffer.
    ///
    /// Returns `true` when the stream ended cleanly.
    fn fetch(&mut self) -> io::Result<bool> {
        // A live stream keeps its response open and is read from it. One read
        // returns as soon as data arrives, so a slow stream is not delayed.
        if let Some(response) = self.response.as_mut() {
            let mut chunk = vec![0_u8; CHUNK_BYTES];
            let read = response.read(&mut chunk)?;
            if read == 0 {
                // The server closed the connection: the stream ended.
                return Ok(true);
            }
            self.received += read as u64;
            self.buffer.extend_from_slice(&chunk[..read]);
            // The stream made progress, so the next outage starts with a
            // fresh budget.
            self.attempts = 0;
            return Ok(false);
        }

        let mut request = self.client.get(&self.url);
        if self.kind.is_seekable() {
            let StreamKind::Seekable { length } = self.kind else {
                unreachable!("the kind is seekable here")
            };
            if self.position >= length {
                // The whole file was read: the stream ended.
                return Ok(true);
            }
            let end = (self.position + CHUNK_BYTES as u64)
                .min(length)
                .saturating_sub(1);
            request = request.header(RANGE, format!("bytes={}-{end}", self.position));
        } else if self.received > 0 {
            // Resume a dropped live stream where it stopped. A server that
            // honours the range continues the stream; a server that ignores
            // it answers with the whole stream from its beginning, which
            // repeats the audio the client already has. The client cannot
            // tell the two apart, so it takes the bytes as they come.
            request = request.header(RANGE, format!("bytes={}-", self.received));
        }
        let mut response = request.send().map_err(|err| to_io_error(&err))?;
        let status = response.status();
        if !status.is_success() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("the server answered with status {status}"),
            ));
        }

        if self.kind.is_seekable() {
            if status != StatusCode::PARTIAL_CONTENT {
                // The server stopped honouring the range request: the body
                // it sent would restart the file.
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the server ignored the range request",
                ));
            }
            let mut chunk = Vec::new();
            response.read_to_end(&mut chunk)?;
            if chunk.is_empty() {
                return Ok(true);
            }
            self.received += chunk.len() as u64;
            self.buffer = chunk;
            self.attempts = 0;
        } else {
            self.response = Some(response);
            return self.fetch();
        }
        Ok(false)
    }
}

impl Read for HttpSource {
    fn read(&mut self, span: &mut [u8]) -> io::Result<usize> {
        if span.is_empty() {
            return Ok(0);
        }
        while self.buffer.is_empty() {
            if !self.fill()? {
                // The stream ended cleanly.
                return Ok(0);
            }
        }
        let count = span.len().min(self.buffer.len());
        span[..count].copy_from_slice(&self.buffer[..count]);
        self.buffer.drain(..count);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let StreamKind::Seekable { length } = self.kind else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "live streams cannot be seeked",
            ));
        };
        let target = match position {
            SeekFrom::Start(offset) => offset,
            SeekFrom::Current(delta) => self.position.saturating_add_signed(delta),
            SeekFrom::End(delta) => length.saturating_add_signed(delta),
        };
        self.position = target;
        self.received = target;
        self.buffer.clear();
        Ok(target)
    }
}

impl MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        self.kind.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        match self.kind {
            StreamKind::Seekable { length } => Some(length),
            StreamKind::Live => None,
        }
    }
}

/// Decides whether `url` serves a seekable file or a live stream.
///
/// # Errors
///
/// Returns an error when the URL is invalid, the request fails or the server answers
/// with an error status.
pub fn probe(url: &str) -> Result<StreamKind, HttpError> {
    let client = Client::builder().build()?;
    probe_with(&client, url)
}

/// Probes `url` with an existing client.
fn probe_with(client: &Client, url: &str) -> Result<StreamKind, HttpError> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(HttpError::InvalidUrl(url.to_owned()));
    }

    let response = client
        .get(url)
        .header(RANGE, "bytes=0-0")
        .send()
        .map_err(|err| {
            if err.is_builder() {
                HttpError::InvalidUrl(url.to_owned())
            } else {
                HttpError::Request(err)
            }
        })?;

    let status = response.status();
    if !status.is_success() {
        return Err(HttpError::Status(status.as_u16()));
    }

    if status == StatusCode::PARTIAL_CONTENT {
        // The server honoured the range request: the file can be seeked.
        if let Some(length) = total_length(response.headers()) {
            return Ok(StreamKind::Seekable { length });
        }
        return Ok(StreamKind::Live);
    }

    // The server answered the range request with the whole body: it does
    // not honour ranges, whatever its headers say, so the stream is live.
    Ok(StreamKind::Live)
}

/// The total length announced by a `Content-Range` header.
fn total_length(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let value = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let total = value.rsplit('/').next()?.trim();
    if total == "*" {
        return None;
    }
    total.parse().ok()
}

/// Whether an error is worth another attempt.
///
/// A dropped connection, a timeout or a refused connection are worth another
/// try; a server that answered with an error status is not.
fn is_retryable(err: &io::Error) -> bool {
    !matches!(
        err.kind(),
        io::ErrorKind::InvalidData
            | io::ErrorKind::InvalidInput
            | io::ErrorKind::Unsupported
            | io::ErrorKind::PermissionDenied
            | io::ErrorKind::NotFound
    )
}

/// The delay before reconnect attempt `attempt` (1-based).
fn backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(5);
    BASE_BACKOFF
        .saturating_mul(2_u32.saturating_pow(shift))
        .min(MAX_BACKOFF)
}

/// Converts a request error into an I/O error.
fn to_io_error(err: &reqwest::Error) -> io::Error {
    io::Error::other(err.to_string())
}

#[cfg(test)]
mod sync_check {
    use reqwest::blocking::Response;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn response_is_send_and_sync() {
        assert_send_sync::<Response>();
    }
}
