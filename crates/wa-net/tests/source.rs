//! HTTP source behaviour against a local server.
//!
//! The server is a plain [`TcpListener`] that answers a handful of request shapes, so the
//! tests need no network access.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::default::get_probe;
use wa_net::{
    CHUNK_BYTES, HttpError, HttpSource, MAX_RECONNECT_ATTEMPTS, MAX_REDIRECTS, StreamKind, probe,
};

/// How the test server answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Honours range requests and advertises `Accept-Ranges`.
    Range,
    /// Ignores range requests and does not advertise them.
    NoRange,
    /// Sends a prefix and drops the connection, then resumes on reconnect.
    Drop,
    /// Advertises `Accept-Ranges` but answers every range request with the
    /// whole body.
    IgnoresRanges,
    /// Answers every request with an error status.
    Status(u16),
    /// Answers every range request with more bytes than were asked for.
    Oversized,
    /// Sends the headers of a file and then stops sending.
    Stall,
}

/// A local HTTP server for the tests.
struct TestServer {
    url: String,
    requests: Arc<AtomicU32>,
    handle: Option<JoinHandle<()>>,
}

impl TestServer {
    /// Starts a server that serves `body`.
    fn start(body: Vec<u8>, mode: Mode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let requests = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&requests);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let body = body.clone();
                let counter = Arc::clone(&counter);
                std::thread::spawn(move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                    serve(stream, &body, mode);
                });
            }
        });
        Self {
            url: format!("http://{address}/audio.wav"),
            requests,
            handle: Some(handle),
        }
    }

    /// Number of connections the server has served.
    fn requests(&self) -> u32 {
        self.requests.load(Ordering::SeqCst)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        // The accept loop owns the listener; detaching it lets the test
        // finish without waiting for the server.
        drop(self.handle.take());
    }
}

/// Serves one connection.
fn serve(mut stream: TcpStream, body: &[u8], mode: Mode) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut range = None;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => return,
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = parse_range(value.trim());
        }
    }

    let total = body.len() as u64;
    match mode {
        Mode::Status(code) => {
            let _ = write!(
                stream,
                "HTTP/1.1 {code} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
        Mode::Range => {
            if let Some((start, end)) = range {
                let end = end
                    .unwrap_or(total.saturating_sub(1))
                    .min(total.saturating_sub(1));
                let length = end.saturating_sub(start).saturating_add(1);
                let _ = write!(
                    stream,
                    "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(&body[start as usize..=end as usize]);
            } else {
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(body);
            }
        }
        Mode::NoRange => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(body);
        }
        Mode::IgnoresRanges => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(body);
        }
        Mode::Oversized => serve_oversized(&mut stream, body, total),
        Mode::Stall => serve_stall(&mut stream),
        Mode::Drop => {
            // The probe asks for the first byte: answer like a live stream.
            if range == Some((0, Some(0))) {
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                );
            } else if let Some((start, _)) = range {
                // A reconnect resumes where the stream stopped.
                let length = total - start;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(&body[start as usize..]);
            } else {
                // The first data request gets a prefix and then a dropped connection.
                let prefix = (total / 4).max(1);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(&body[..prefix as usize]);
            }
        }
    }
    let _ = stream.flush();
}

/// Answers a range request with four times the file, whatever was asked for.
fn serve_oversized(stream: &mut TcpStream, body: &[u8], total: u64) {
    let length = total * 4;
    let _ = write!(
        stream,
        "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes 0-{}/{total}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n",
        total.saturating_sub(1)
    );
    let mut written = 0_u64;
    while written < length {
        let count = usize::try_from(total.min(length - written)).unwrap_or(0);
        if count == 0 {
            break;
        }
        let _ = stream.write_all(&body[..count]);
        written += u64::try_from(count).unwrap_or(0);
    }
}

/// Announces a body and never sends it.
fn serve_stall(stream: &mut TcpStream) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.flush();
    std::thread::sleep(Duration::from_secs(30));
}

/// The byte of the endless stream at `index`.
///
/// The value is a hash of the index, so a gap or a repetition in the stream
/// cannot hide behind a repeating pattern.
fn stream_byte(index: u64) -> u8 {
    let mut hash = index.wrapping_add(0x9E37_79B9_7F4A_7C15);
    hash = (hash ^ (hash >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    hash = (hash ^ (hash >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((hash >> 32) as u8) ^ (hash as u8)
}

/// A server that serves an endless stream and drops the connection after a
/// fixed number of bytes.
///
/// The stream is chunked and never ends: the connection is dropped without
/// the terminating chunk, so the client sees a broken stream. A reconnect
/// that carries a range header resumes at that offset.
struct EndlessServer {
    url: String,
    /// Data requests seen; the probe is not counted.
    requests: Arc<AtomicU32>,
    handle: Option<JoinHandle<()>>,
}

impl EndlessServer {
    /// Starts a server that drops the connection every `drop_after` bytes.
    fn start(drop_after: u64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let requests = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&requests);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let counter = Arc::clone(&counter);
                std::thread::spawn(move || serve_endless(stream, drop_after, &counter));
            }
        });
        Self {
            url: format!("http://{address}/live.wav"),
            requests,
            handle: Some(handle),
        }
    }

    /// Number of data requests the server has served.
    fn requests(&self) -> u32 {
        self.requests.load(Ordering::SeqCst)
    }
}

impl Drop for EndlessServer {
    fn drop(&mut self) {
        drop(self.handle.take());
    }
}

/// Serves one connection of the endless stream.
fn serve_endless(mut stream: TcpStream, drop_after: u64, requests: &Arc<AtomicU32>) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut range = None;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => return,
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = parse_range(value.trim());
        }
    }

    if range == Some((0, Some(0))) {
        // The probe asks for the first byte: answer like a live stream.
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.flush();
        return;
    }

    requests.fetch_add(1, Ordering::SeqCst);
    let start = range.map_or(0, |(start, _)| start);
    if start > 0 {
        let _ = write!(
            stream,
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
        );
    } else {
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
        );
    }

    let mut written = 0_u64;
    while written < drop_after {
        let count = 4_096_u64.min(drop_after - written);
        let mut data = vec![0_u8; count as usize];
        for (index, byte) in data.iter_mut().enumerate() {
            *byte = stream_byte(start + written + index as u64);
        }
        let _ = write!(stream, "{count:x}\r\n");
        let _ = stream.write_all(&data);
        let _ = write!(stream, "\r\n");
        written += count;
    }
    let _ = stream.flush();
    // The connection closes without the terminating chunk: the stream broke.
    drop(stream);
}

/// A server that answers every request with a redirect.
///
/// With no location the server redirects to a new path every time, so a
/// chain never repeats itself.
struct RedirectServer {
    url: String,
    requests: Arc<AtomicU32>,
    handle: Option<JoinHandle<()>>,
}

impl RedirectServer {
    /// Starts a server that redirects every request to `location`.
    fn start(location: Option<&str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let requests = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&requests);
        let location = location.map(str::to_owned);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let counter = Arc::clone(&counter);
                let location = location.clone();
                std::thread::spawn(move || serve_redirect(stream, location.as_deref(), &counter));
            }
        });
        Self {
            url: format!("http://{address}/audio.wav"),
            requests,
            handle: Some(handle),
        }
    }

    /// Number of requests the server has served.
    fn requests(&self) -> u32 {
        self.requests.load(Ordering::SeqCst)
    }
}

impl Drop for RedirectServer {
    fn drop(&mut self) {
        drop(self.handle.take());
    }
}

/// Serves one connection of the redirect server.
fn serve_redirect(mut stream: TcpStream, location: Option<&str>, counter: &AtomicU32) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => return,
        }
        if line.trim_end().is_empty() {
            break;
        }
    }

    let count = counter.fetch_add(1, Ordering::SeqCst);
    let target = match location {
        Some(location) => location.to_owned(),
        None => format!("/next/{count}"),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.flush();
}

/// Parses a `bytes=start-end` range header.
fn parse_range(value: &str) -> Option<(u64, Option<u64>)> {
    let rest = value.strip_prefix("bytes=")?;
    let (start, end) = rest.split_once('-')?;
    let start = start.trim().parse().ok()?;
    let end = end.trim();
    if end.is_empty() {
        return Some((start, None));
    }
    Some((start, end.parse().ok()))
}

#[test]
fn a_redirect_chain_longer_than_the_limit_is_refused() {
    let server = RedirectServer::start(None);

    let error = HttpSource::open(&server.url).expect_err("a long redirect chain must fail");
    assert!(
        error.to_string().contains("redirect"),
        "unexpected error: {error}"
    );

    // The client stops at the limit: the original request and the
    // redirects it was allowed to follow.
    assert_eq!(
        server.requests(),
        u32::try_from(MAX_REDIRECTS).expect("the limit fits in u32") + 1,
        "the client followed more redirects than the limit allows"
    );
}

#[test]
fn a_redirect_to_another_scheme_is_refused() {
    let server = RedirectServer::start(Some("ftp://example.invalid/file"));

    let error = HttpSource::open(&server.url).expect_err("a redirect to another scheme must fail");
    match &error {
        HttpError::Request(cause) => {
            assert!(
                cause.is_redirect(),
                "the redirect was not refused by the policy: {cause}"
            );
            assert!(
                cause_messages(cause).contains("refusing to follow a redirect to another scheme"),
                "unexpected error: {cause}"
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(server.requests(), 1, "the redirect was followed");
}

/// The messages of an error and of everything that caused it.
fn cause_messages(error: &dyn std::error::Error) -> String {
    use std::fmt::Write as _;

    let mut messages = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let _ = write!(messages, "; {cause}");
        source = cause.source();
    }
    messages
}

/// The WAV fixture the server serves.
fn fixture_bytes() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join("chirp_44100_stereo.wav");
    std::fs::read(path).expect("read the fixture")
}

/// Reads a whole source.
fn read_all(mut source: HttpSource) -> Vec<u8> {
    use std::io::Read;
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).expect("read");
    bytes
}

#[test]
fn a_range_server_is_seekable_and_decodes() {
    let body = fixture_bytes();
    let server = TestServer::start(body.clone(), Mode::Range);

    let kind = probe(&server.url).expect("probe");
    assert_eq!(
        kind,
        StreamKind::Seekable {
            length: body.len() as u64
        }
    );

    let source = HttpSource::open(&server.url).expect("open");
    assert!(source.kind().is_seekable());

    // Decoding through symphonia proves the source behaves like a file.
    let stream = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    hint.with_extension("wav");
    let mut reader = get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .expect("probe the stream");
    let track = reader
        .default_track(TrackType::Audio)
        .expect("audio track")
        .clone();
    let params = track
        .codec_params
        .as_ref()
        .and_then(CodecParameters::audio)
        .cloned()
        .expect("audio parameters");
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .expect("decoder");

    let mut frames = 0_u64;
    while let Ok(Some(packet)) = reader.next_packet() {
        if packet.track_id != track.id {
            continue;
        }
        let buffer = decoder.decode(&packet).expect("decode");
        frames += buffer.frames() as u64;
    }
    assert_eq!(frames, 44_100);
}

#[test]
fn reading_past_the_end_of_a_file_reports_the_end() {
    let body = fixture_bytes();
    let server = TestServer::start(body.clone(), Mode::Range);

    let mut source = HttpSource::open(&server.url).expect("open");
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).expect("read");
    assert_eq!(bytes, body);

    // Reading past the end reports the end of the stream, not an error.
    let mut extra = [0_u8; 16];
    assert_eq!(source.read(&mut extra).expect("read"), 0);
}

#[test]
fn a_server_without_ranges_is_live_and_cannot_seek() {
    let body = fixture_bytes();
    let server = TestServer::start(body.clone(), Mode::NoRange);

    assert_eq!(probe(&server.url).expect("probe"), StreamKind::Live);

    let mut source = HttpSource::open(&server.url).expect("open");
    assert!(!source.kind().is_seekable());
    assert!(
        std::io::Seek::seek(&mut source, std::io::SeekFrom::Start(0)).is_err(),
        "a live stream must not seek"
    );

    let bytes = read_all(source);
    assert_eq!(bytes, body);
}

#[test]
fn a_dropped_connection_is_reconnected() {
    let body = fixture_bytes();
    let server = TestServer::start(body.clone(), Mode::Drop);

    assert_eq!(probe(&server.url).expect("probe"), StreamKind::Live);

    let source = HttpSource::open(&server.url).expect("open");
    let bytes = read_all(source);
    assert_eq!(bytes, body, "the stream was not resumed after the drop");
}

#[test]
fn an_endless_stream_that_breaks_is_reconnected_without_losing_the_position() {
    // The server drops the connection every 64 KiB, so the client has to
    // reconnect several times while the stream is still running.
    let server = EndlessServer::start(64 * 1024);

    let mut source = HttpSource::open(&server.url).expect("open");
    assert_eq!(source.kind(), StreamKind::Live);

    let mut received: Vec<u8> = Vec::new();
    let mut buffer = [0_u8; 4 * 1024];
    while received.len() < 400 * 1024 {
        let count = source.read(&mut buffer).expect("read");
        assert!(
            count > 0,
            "the endless stream ended after {} bytes",
            received.len()
        );
        for (index, byte) in buffer[..count].iter().enumerate() {
            let position = received.len() + index;
            assert_eq!(
                *byte,
                stream_byte(position as u64),
                "byte {position} does not follow the stream"
            );
        }
        received.extend_from_slice(&buffer[..count]);
        assert!(
            source.buffered_bytes() <= CHUNK_BYTES,
            "the buffer holds {} bytes, more than the {CHUNK_BYTES} byte bound",
            source.buffered_bytes()
        );
    }

    assert!(
        server.requests() > 1,
        "the broken stream was not reconnected"
    );
    assert_eq!(
        source.position(),
        u64::try_from(received.len()).expect("the length fits in u64"),
        "the position does not match the delivered bytes"
    );
}

#[test]
fn a_stream_that_never_delivers_gives_up_after_five_attempts() {
    let server = EndlessServer::start(0);

    let mut source = HttpSource::open(&server.url).expect("open");
    let mut buffer = [0_u8; 64];
    source
        .read(&mut buffer)
        .expect_err("a stream that never delivers must fail");

    assert_eq!(
        server.requests(),
        MAX_RECONNECT_ATTEMPTS + 1,
        "the reconnect budget did not hold at {MAX_RECONNECT_ATTEMPTS} attempts"
    );
}

#[test]
fn a_server_that_ignores_ranges_is_live() {
    let body = fixture_bytes();
    let server = TestServer::start(body.clone(), Mode::IgnoresRanges);

    // The server advertises `Accept-Ranges` but answers a range request
    // with the whole body: the stream cannot be seeked.
    assert_eq!(probe(&server.url).expect("probe"), StreamKind::Live);

    let source = HttpSource::open(&server.url).expect("open");
    assert!(!source.kind().is_seekable());
    let bytes = read_all(source);
    assert_eq!(bytes, body);
}

#[test]
fn a_server_that_sends_more_than_the_range_does_not_fill_the_buffer() {
    let body = fixture_bytes();
    let server = TestServer::start(body.clone(), Mode::Oversized);

    let mut source = HttpSource::open(&server.url).expect("open");
    let mut buffer = [0_u8; 8 * 1024];
    let error = source
        .read(&mut buffer)
        .expect_err("a body larger than the requested range must fail");
    assert!(
        error.to_string().contains("more than the requested range"),
        "unexpected error: {error}"
    );
    assert!(
        source.buffered_bytes() <= CHUNK_BYTES,
        "the buffer holds {} bytes, more than the {CHUNK_BYTES} byte bound",
        source.buffered_bytes()
    );
}

#[test]
fn a_server_that_stops_sending_does_not_hang_the_source() {
    let server = TestServer::start(Vec::new(), Mode::Stall);

    let mut source =
        HttpSource::open_with_timeout(&server.url, Duration::from_millis(200)).expect("open");
    let mut buffer = [0_u8; 64];

    // The read runs in a thread, so a source that blocks forever fails the
    // test instead of hanging it.
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(source.read(&mut buffer).is_err());
    });
    let failed = receiver
        .recv_timeout(Duration::from_secs(30))
        .expect("the source hung on a server that stopped sending");
    assert!(failed, "the read did not fail");

    assert!(
        server.requests() > 1,
        "the stalled connection was not reconnected: the server saw {} requests",
        server.requests()
    );
}

#[test]
fn an_error_status_is_reported() {
    let server = TestServer::start(Vec::new(), Mode::Status(500));

    match probe(&server.url) {
        Err(HttpError::Status(code)) => assert_eq!(code, 500),
        other => panic!("expected a status error, got {other:?}"),
    }
}

#[test]
fn an_invalid_url_is_reported() {
    match probe("ftp://example.invalid/audio.wav") {
        Err(HttpError::InvalidUrl(_)) => {}
        other => panic!("expected an invalid URL error, got {other:?}"),
    }
}
