# M7 — Advanced features: design

- **Status:** Approved (builder check resolved 2026-12-25)
- **Date:** 2026-12-25
- **Milestone:** M7 — Advanced features (P1/P2)

## Intent

The features that made Winamp feel modern: crossfade, playback
speed, streaming, device-failure recovery, multichannel, tag
writing and localisation. Replay gain is already delivered (M6),
so it is not re-scoped here. Opus and WavPack are deferred
(pure-Rust only; recorded as ADR-0017).

## Goals

1. **Crossfade** — a two-source mixer in `wa-audio`: the engine
   keeps an outgoing and an incoming `Session`, mixing with gain
   ramps over a configurable fade window.
2. **Playback speed** — WSOLA time-stretch in `wa-dsp`, wired
   into the `Session` decode path (not the `DspChain`).
3. **Device-failure recovery** — on sink error, the engine
   restarts the sink with backoff, resyncs to the current
   position, and falls back to the default device when the
   configured device stays dead.
4. **Multichannel** — `ChannelMix` generalised from
   1↔2 channels to named layouts (mono, stereo, quad, 5.1, 7.1)
   with standard downmix/upmix coefficients.
5. **Streaming** — a new `wa-net` crate: an HTTP `MediaSource`
   for symphonia, covering live radio (no seek, reconnect,
   buffering state) and HTTP file URLs (Range requests, seekable).
6. **Codecs** — symphonia `mkv` and `adpcm` features enabled;
   `aiff` verified (feature already on).
7. **Tag writing** — `wa-metadata` write API (lofty) plus a
   `winamp-rs tag` CLI (get/set) that preserves unknown frames.
8. **Localisation** — a `wa-ui` string table with locale files,
   English embedded, one additional locale shipped, fallback to
   English for missing keys.

## Non-goals

- Opus and WavPack decoding (deferred; ADR-0017).
- Tracker modules, MIDI, CD audio, WMA/DRM, video (unchanged
  non-goals).
- AVS/MilkDrop, Maki scripts (unchanged).
- Out-of-process plugins, legacy binary plugin bridge
  (unchanged; M8 stretch).
- Tag writing of artwork or replay-gain tags (write the modelled
  fields only; `REPLAYGAIN_*` tags are read-only in M7).

## Approaches

### Speed: WSOLA in `Session`, not in `DspChain`

The `DspChain` clamps the final stage's output to the input frame
count (the M6 in-place engine-hook contract), so a speed stage in
the chain cannot change the frame count. WSOLA therefore lives
inside `Session`, between decoder staging and the resampler —
the same shape as `ResamplerStage`. The session tracks source
frames consumed and output frames produced, so the engine's
position scale combines the resampler ratio and the speed ratio.
Speed is a session property set at open; changing speed mid-track
re-opens the session through the existing seek/flush protocol.
Range: 0.5×–2.0× (the ½×–2× growth bound), pitch preserved.

Rejected: a `DspStage` speed stage (clamped by the chain);
sample-rate-based speed (changes pitch, breaks the position
clock); a separate engine rate conversion (duplicates the
resampler).

### Crossfade: two-source mixer in the engine

The engine holds `session` (current) and `next_session`
(incoming). `produce` decodes both, applies complementary gain
ramps over `fade_frames`, and mixes. The player opens the next
session when the current track has `fade_frames` remaining
(`StreamFormat::frames` known for files; live streams never
crossfade). Configuration: `playback.crossfade_seconds`
(default 0 = off). Fade curves: equal-power (sine/cosine) —
energy envelope matches the configured curve. During a fade the
outgoing session keeps producing until exhausted; if the next
session fails to open, the current track plays out normally.

Rejected: two `Player` instances (duplicates the engine, ring
and clock); crossfade in `wa-ui` (wrong layer); linear ramps
(energy dips at the midpoint).

### Device-failure recovery: sink restart with backoff

`poll_device` already surfaces sink errors as `DeviceLost`.
Recovery: the engine stops and restarts the sink (bounded
backoff, e.g. 100 ms doubling to 2 s, max 5 attempts), then
re-opens the current session at the current source frame and
flushes the ring. If the configured device fails repeatedly,
`wa-output-cpal` falls back to the default device and reports
it via an event. The player stays playing; only an exhausted
retry budget stops playback.

Rejected: immediate restart with no backoff (hot loop on a dead
device); player-level recovery (the player does not own the
sink lifecycle).

### Multichannel: count-based layouts, standard coefficients

`StreamFormat` already allows 1..=8 channels. `ChannelMix`
generalises to a `ChannelLayout` enum (Mono, Stereo, Quad, 5.1,
7.1) with the conventional ordering L, R, C, LFE, Ls, Rs, Lb,
Rb. Downmix: centre and surrounds contribute 0.707 to the
stereo pair; LFE is dropped. Upmix: L/R duplicated to Ls/Rs
(and Lb/Rb for 7.1). `wa-output-cpal` maps `StreamConfig`
channel counts to layouts (1→Mono, 2→Stereo, 4→Quad, 6→5.1,
8→7.1); other counts fall back to stereo with a warning event.

Rejected: a full speaker-position model (overkill for a
desktop player); pass-through only (devices with 5.1 layouts
would never get surround content).

### Streaming: `MediaSource` over HTTP

`wa-codec` gains `open_url(url)` returning a decoder backed by
an HTTP `MediaSource` (symphonia's `MediaSourceStream`). Both
`http://` and `https://` are supported (TLS via rustls).
Live-vs-file is decided by a probe: a Range/HEAD request —
seekable when the server honours Range (`Accept-Ranges:
bytes` and a `Content-Length`), live otherwise. Live streams
(`is_stream`, no seek, unknown length) reconnect with backoff
on drop, up to 5 attempts, then report an error event;
buffering is reported via engine events. The fetch runs on
the decode thread (not the real-time callback), using a
blocking client; no async runtime on the audio path. The
`DecoderOpener` tries, in order: plugin, URL, file.

Rejected: a custom decoder (duplicates symphonia's format
readers); an async runtime in the decode loop (the decode
thread is synchronous by design).

### Tag writing: read-modify-write

`wa-metadata::write_tags(path, &Tags)` reads the existing tag
block, applies the modelled fields, and writes it back with
lofty, preserving unknown frames in `Tags::extra`. Coverage:
all formats the read API covers (ID3v2, Vorbis comments,
MP4 `ilst`, APEv2, WAV/AIFF RIFF INFO). Writes are patches:
only the fields supplied change; artwork and `REPLAYGAIN_*`
tags are preserved untouched. The CLI `winamp-rs tag get
<file>` prints tags; `winamp-rs tag set <file> --title …`
writes.

Rejected: rebuilding the tag block from scratch (loses
unknown frames); a separate tag-file format.

### Localisation: string table with locale files

`wa-ui` gains a `Strings` table keyed by `StringId`; locale
files (`locales/<id>.toml`) are loaded from the data directory
with an embedded English fallback; missing keys fall back to
English. `UiSettings` gains a `locale` field. Scope: the
strings the UI actually renders (window titles, transport
labels, status text). English plus one additional locale
(German) ship in M7.

## Builder-check resolutions (2026-12-25)

Builder calls made when the builder check raised these; the
two user decisions are marked.

- **Streaming (user):** HTTPS in scope (rustls); live-vs-file
  by Range/HEAD probe; reconnect cap 5 with backoff.
- **Tag writing (user):** all read-API formats; patch
  semantics; artwork and `REPLAYGAIN_*` preserved.
- **Crossfade boundaries (builder):** a fade only starts when
  the next track's length is known and at least the fade
  window; at playlist end the last track plays out with no
  fade; if the next session fails to open, the current track
  plays out; seek/pause/stop cancels an in-progress fade
  (incoming session dropped, current continues); repeat and
  shuffle resolve the next track through the player's normal
  advance before opening.
- **Multichannel coefficients (builder):** layout inferred
  from channel count (1→Mono, 2→Stereo, 4→Quad, 6→5.1,
  8→7.1). Downmix: centre and surrounds contribute 0.707 to
  the stereo pair; LFE dropped. Upmix: L/R duplicated to
  Ls/Rs (and Lb/Rb for 7.1) at gain 1.0; LFE zero. Energy
  conservation is checked per conversion in tests.
- **Speed (builder):** speed applies to seekable sources
  only; live streams ignore it (documented). Mid-track
  changes re-open the session through the seek/flush
  protocol, resuming within one decode chunk. WSOLA: window
  1024 samples, hop 256 (75% overlap), similarity search
  within ±window/4; pitch preservation checked by spectral
  centroid in tests, in addition to the no-clicks check.
- **Device-failure recovery (builder):** any sink error from
  `take_error` triggers recovery; backoff 100 ms doubling to
  2 s, max 5 attempts; fallback to the default device is
  sticky for the session (no auto-revert); resync re-opens
  the current session at the output-frame position mapped
  back through `position_scale`.
- **Localisation (builder):** the string inventory is every
  string `wa-ui` renders; locale files live in
  `data_dir/locales/<id>.toml`, with embedded English as the
  fallback (missing file or missing key → English). German
  translations are written by the implementer.

## Scope breakdown (for the plan)

1. **Crossfade** — `wa-audio` two-session mixer, `EngineConfig`
   fade window, player pre-open of the next track, config
   `playback.crossfade_seconds`, tests (energy envelope).
2. **WSOLA speed** — `wa-dsp` WSOLA stage, `Session` wiring,
   position-scale combination, `playback.speed` config, CLI/UI
   speed control, tests (duration ratio, spectral flux).
3. **Device-failure recovery** — engine retry/backoff, sink
   restart, default-device fallback, tests with a failing fake
   sink.
4. **Multichannel** — `ChannelLayout` + generalised
   `ChannelMix`, cpal layout mapping, tests (channel count +
   energy conservation).
5. **Gapless verification** — LAME delay/padding tests against
   the existing LAME-tagged fixtures (decode MP3, compare to
   reference WAV/FLAC decode).
6. **Streaming** — `wa-net` crate (HTTP `MediaSource`, live +
   file), `wa-codec::open_url`, `DecoderOpener` URL path,
   `play` accepts URLs, buffering/reconnect events, tests
   against a local HTTP server fixture.
7. **Codecs** — symphonia `mkv` + `adpcm` features, `aiff`
   verification tests, ADR-0017 (Opus/WavPack deferral).
8. **Tag writing** — `wa-metadata` write API, `winamp-rs tag`
   CLI, round-trip tests preserving unknown frames.
9. **Localisation** — `wa-ui` string table, locale loading,
   German locale, fallback tests.
10. **Documentation** — ADR-0017, feature matrix + project
    status updates (M7 rows), README `tag` command.

## Acceptance criteria

- Crossfade: fade window energy envelope matches the
  configured curve (test).
- Speed: duration ratio within 1% at 0.5×, 1.5× and 2.0×;
  spectral-flux check shows no clicks (test).
- Gapless: concatenated LAME-encoded fixtures play with no
  gap and no duplicated/dropped samples (test against decoded
  reference PCM).
- Streaming: HTTP source plays, reconnects on drop, reports
  buffering state (test against a local server).
- Device loss: simulated stream error triggers recovery within
  a bounded time and resumes at the correct position (test).
- Multichannel: channel count + energy conservation (test).
- Tag writing: round-trip preserves unknown frames (test).
- Opus and WavPack decisions recorded as ADR-0017.
- `cargo fmt --all -- --check`, `cargo clippy --workspace
  --all-targets -- -D warnings`, `cargo test --workspace` green.
