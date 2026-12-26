//! HTTP source behaviour against a local server.
//!
//! The server is a plain [`TcpListener`] that answers a handful of request shapes, so the
//! tests need no network access.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread::JoinHandle;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::default::get_probe;
use wa_net::{HttpError, HttpSource, StreamKind, probe};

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
}

/// A local HTTP server for the tests.
struct TestServer {
    url: String,
    handle: Option<JoinHandle<()>>,
}

impl TestServer {
    /// Starts a server that serves `body`.
    fn start(body: Vec<u8>, mode: Mode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let body = body.clone();
                std::thread::spawn(move || serve(stream, &body, mode));
            }
        });
        Self {
            url: format!("http://{address}/audio.wav"),
            handle: Some(handle),
        }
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
