# M7 — Advanced features Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Crossfade, playback speed (WSOLA), device-failure recovery, multichannel, HTTP streaming (`wa-net`), extended codecs, tag writing, and localisation — the features that made Winamp feel modern.

**Architecture:** Crossfade and speed live in `wa-audio`'s `Session`/engine (two-session mixer; WSOLA between decoder staging and the resampler, because the `DspChain` clamps the final stage to the input frame count). Streaming is a new `wa-net` crate producing an HTTP `MediaSource` for symphonia. Tag writing is read-modify-write in `wa-metadata`. Localisation is a `wa-ui` string table with locale files.

**Tech Stack:** Rust 1.89+, edition 2024; symphonia 0.6 (features `mkv`, `adpcm` added); reqwest (blocking, rustls-tls); lofty (write); tokio not on the audio path.

**Spec:** `docs/superpowers/specs/2026-12-25-m7-advanced-features-design.md`

## Global Constraints

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` must all be green before any task is called done.
- Commits via the eval `commit` namespace only (`commit.draft({ repo: "../winamp-rs" })`, `d.take(...)`, `d.commit(...)`) — never `git add` / `git commit -a`.
- Never modify the upstream `../winamp` tree; clean-room only, no upstream code or assets copied.
- Audio path invariants: the RT callback only pulls from the ring — no alloc, lock, log, or block there; DSP runs on the decode thread.
- `#![forbid(unsafe_code)]` everywhere except the wa-ui host module and `wa-plugin-host`.
- Speed range is 0.5×–2.0× (the ½×–2× growth bound); out-of-range values are rejected at the API boundary.
- Crossfade fade window: `PlaybackConfig::crossfade_ms` (already exists, default 0 = off); a fade only starts when the next track's length is known and at least the fade window.
- Streaming: HTTPS via rustls; live-vs-file by Range/HEAD probe; reconnect cap 5 with backoff.
- Tag writes are patches: only supplied fields change; artwork and `REPLAYGAIN_*` tags are preserved untouched.

## Review Focus

- **Crossfade with a next track shorter than the fade window, or a live-stream next track (unknown length)** → no fade; the current track plays out. Test in Task 4.
- **Speed on a live stream** → ignored (documented); speed change mid-track re-opens the session at the current source position, within one decode chunk. Test in Task 3.
- **Streaming server that ignores Range, or returns 4xx/5xx** → live mode, or an error event with no panic. Test in Task 7.
- **Tag write on a file with no tag block** → creates one; write to a missing/read-only file → error, not panic. Test in Task 9.
- **Device error during a crossfade (two sessions live)** → recovery re-opens the current session only; the incoming session is dropped. Test in Task 5.

---

### Task 1: Multichannel `ChannelMix`

**Files:**
- Modify: `crates/wa-audio/src/dsp.rs` (generalise `ChannelMix`; add `ChannelLayout`)
- Modify: `crates/wa-audio/src/session.rs` (only if `ChannelMix::new` call sites need the new signature — they do not)
- Test: `crates/wa-audio/tests/dsp.rs`

**Interfaces:**
- Consumes: `StreamFormat` (1..=8 channels, `crates/wa-core/src/pcm.rs`); existing `ChannelMix::new(source: u16, output: u16) -> Result<Self, AudioError>` and `apply(&self, source: &[f32], output: &mut [f32]) -> usize`.
- Produces: `pub enum ChannelLayout { Mono, Stereo, Quad, Surround51, Surround71 }` with `pub const fn from_channel_count(channels: u16) -> Option<Self>` (1→Mono, 2→Stereo, 4→Quad, 6→Surround51, 8→Surround71, other→`None`) and `pub const fn channel_count(self) -> u16`. `ChannelMix::new` accepts any pair in `1..=8` (reject only counts outside `1..=8` with `AudioError::UnsupportedChannelMix`).

Conversion rules (canonical channel order L, R, C, LFE, Ls, Rs, Lb, Rb; per-layout presence: Mono={L}, Stereo={L,R}, Quad={L,R,Ls,Rs}, Surround51={L,R,C,LFE,Ls,Rs}, Surround71={all}):
- Downmix to stereo: `L_out = L + 0.707*C + 0.707*(Ls + Lb)` (terms only for channels present); `R_out = R + 0.707*C + 0.707*(Rs + Rb)`. LFE dropped.
- Downmix to mono: mean of all non-LFE channels present.
- Upmix: L→L, R→R, C→0, LFE→0; Ls→L, Rs→R (gain 1.0); Lb→L, Rb→R (gain 1.0) for 7.1.
- Same layout: identity copy.
- All other pairs (e.g. 5.1→Quad): map by canonical position; channels present in source but not in target are dropped with the 0.707 downmix coefficient into L/R when the target is stereo, and dropped otherwise; channels in target but not in source get 0.0 (or the upmix duplication above).

- [ ] **Step 1: Write the failing tests** in `crates/wa-audio/tests/dsp.rs`: `from_channel_count` mapping for 1, 2, 4, 6, 8 and `None` for 3, 5, 7; 5.1→stereo coefficient check (input L=1.0, C=1.0, Ls=1.0 → `L_out = 1.0 + 0.707 + 0.707`); stereo→5.1 upmix (L=1.0 → L=1.0, Ls=1.0, C=0, LFE=0); 5.1→mono mean; 1→2 and 2→1 unchanged (existing behaviour).
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-audio --test dsp`
Expected: FAIL (compilation errors or assertion failures — `ChannelMix::new(6, 2)` currently returns `Err`).

- [ ] **Step 3: Implement `ChannelLayout` and the generalised `ChannelMix::apply`** in `crates/wa-audio/src/dsp.rs`. Keep the `is_identity()` helper; `apply` builds a per-frame canonical-slot conversion. Add a `// SAFETY`-free plain implementation — no unsafe involved.
- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p wa-audio --test dsp && cargo test -p wa-audio`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-audio/src/dsp.rs", "crates/wa-audio/tests/dsp.rs");
await d.commit("wa-audio: generalise ChannelMix to multichannel layouts", {
  body: ["ChannelLayout (mono, stereo, quad, 5.1, 7.1) with standard 0.707 downmix coefficients and L/R duplication upmix."],
});
```

---

### Task 2: WSOLA time-stretch stage in `wa-dsp`

**Files:**
- Create: `crates/wa-dsp/src/wsola.rs`
- Modify: `crates/wa-dsp/src/lib.rs` (export `WsolaStage`)
- Test: `crates/wa-dsp/tests/wsola.rs`

**Interfaces:**
- Consumes: nothing from other tasks; `wa-dsp`'s existing `analyser` helpers may be reused for the spectral-flux test.
- Produces:
  - `pub struct WsolaStage` with `pub fn new(speed: f32, channels: u16) -> Result<Self, WsolaError>` (rejects speed outside `0.5..=2.0` and `channels == 0`), `pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> usize` (consumes whole frames of `input`, writes up to `output.len() / channels` frames, returns frames written), `pub fn reset(&mut self)`, `pub fn delay_frames(&self) -> u64` (WSOLA latency in output frames).
  - `pub enum WsolaError` (thiserror): `InvalidSpeed { speed: f32 }`, `InvalidChannels { channels: u16 }`.
- Algorithm: window 1024 samples per channel, hop 256 (75% overlap), similarity search within ±256 samples of the nominal position (normalised cross-correlation), Hann window, overlap-add. Speed `s` means output frames = input frames / `s` (speed 2.0 → half as many frames).

- [ ] **Step 1: Write the failing tests** in `crates/wa-dsp/tests/wsola.rs`: (a) duration ratio within 1% at 0.5, 1.5, 2.0 on a synthetic chirp buffer; (b) no clicks: spectral flux (sum of positive log-magnitude deltas across a 512-point Hann FFT, per 10 ms hop) of stretched output below a threshold derived from the unstretched reference; (c) pitch preserved: spectral centroid of output within 5% of input centroid for a sine burst; (d) `new` rejects speed 0.4 and 2.1.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-dsp --test wsola`
Expected: FAIL (missing `WsolaStage`).

- [ ] **Step 3: Implement `WsolaStage`** in `crates/wa-dsp/src/wsola.rs`. Buffers are owned by the stage (no allocation in `process` after construction); the stage consumes `input` frame-by-frame, buffers a window, searches the best alignment, overlap-adds into an internal output staging, and drains complete frames into the caller's `output`.
- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p wa-dsp --test wsola && cargo test -p wa-dsp`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-dsp/src/wsola.rs", "crates/wa-dsp/src/lib.rs", "crates/wa-dsp/tests/wsola.rs");
await d.commit("wa-dsp: WSOLA time-stretch stage", {
  body: ["Window 1024, hop 256, similarity search ±256. Speed 0.5x-2.0x, pitch preserved."],
});
```

---

### Task 3: Speed in `Session`, engine, and player

**Files:**
- Modify: `crates/wa-audio/src/session.rs` (WSOLA stage between `source` staging and resampler)
- Modify: `crates/wa-audio/src/engine.rs` (`Engine::open` takes speed; `EngineConfig::speed`)
- Modify: `crates/wa-player/src/lib.rs` (`Player::set_speed`; store speed in `Coordinator`; pass on open)
- Modify: `crates/wa-config/src/schema.rs` (`PlaybackConfig::speed: f32`, default 1.0)
- Modify: `crates/wa-app/src/commands.rs` (wire `config.playback.speed` into `Player::start` call sites)
- Test: `crates/wa-audio/tests/engine.rs`, `crates/wa-player/tests/player.rs`

**Interfaces:**
- Consumes: `WsolaStage` (Task 2); `Session::new(decoder, output_format, start_frame)` → becomes `Session::new(decoder, output_format, start_frame, speed: f32)`.
- Produces: `Engine::open(&self, decoder: Box<dyn Decoder>, start_frame: u64, speed: f32) -> Result<(), AudioError>` (speed is per-open; the player passes its stored speed on every open); `Player::set_speed(&self, speed: f32) -> Result<(), PlayerError>` (re-opens the current track at the current source position); `PlaybackConfig::speed: f32` (default 1.0, validated 0.5..=2.0; out-of-range values clamp to the range on load with a warning via the existing config validation path).

Position mapping: the session's `delay_frames()` includes the WSOLA delay; the engine's `position_scale` becomes `resampler_ratio * speed` (output frames per source frame), so `PlayerStatus` position (output frames) maps back to source frames for seek and for `set_speed` re-open. Live streams (no known length) ignore speed — the session runs at 1.0 and `set_speed` is a no-op returning `Ok(())`.

- [ ] **Step 1: Write the failing tests**: session with speed 2.0 produces approximately half the frames of speed 1.0 for the same input (within 1%); `delay_frames()` at speed 2.0 exceeds the resampler-only delay; `Player::set_speed(2.0)` on a playing track keeps playback running and `PlayerStatus` position continues monotonically.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-audio --test engine && cargo test -p wa-player --test player`
Expected: FAIL (signature mismatches).

- [ ] **Step 3: Implement the speed plumbing** as specified in the Interfaces block. Update every `Engine::open` / `Session::new` call site in `wa-audio`, `wa-player`, `wa-app`, and tests.
- [ ] **Step 4: Run the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: PASS (all green).

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("Player: playback speed via WSOLA in the session", {
  body: ["Session runs a WSOLA stage before the resampler; position scale combines resampler ratio and speed. Live streams ignore speed."],
});
```

---

### Task 4: Crossfade two-session mixer

**Files:**
- Modify: `crates/wa-audio/src/engine.rs` (`DecodeThread::next_session`, `EngineCommand::OpenNext`, fade mixing in `produce`)
- Modify: `crates/wa-player/src/lib.rs` (pre-open the next track when `fade_frames` remain)
- Modify: `crates/wa-app/src/commands.rs` (pass `config.playback.crossfade_ms` into the engine config)
- Test: `crates/wa-audio/tests/engine.rs`

**Interfaces:**
- Consumes: `EngineConfig::fade_frames: usize` (computed from `PlaybackConfig::crossfade_ms` at the output sample rate; 0 disables crossfading).
- Produces: `EngineCommand::OpenNext { decoder: Box<dyn Decoder>, start_frame: u64 }`; `Engine::open_next(&self, decoder, start_frame) -> Result<(), AudioError>`; `DecodeThread` gains `next_session: Option<Session>` and fade progress state.

Rules (from the design): a fade only starts when the next track's length is known and at least the fade window; at playlist end the last track plays out with no fade; if the next session fails to open, the current track plays out; seek/pause/stop cancels an in-progress fade (incoming session dropped, current continues); repeat/shuffle resolve the next track through the player's normal advance before opening. Mixing is equal-power: outgoing gain `cos(π/2 · t)`, incoming gain `sin(π/2 · t)` over the fade window.

- [ ] **Step 1: Write the failing tests**: (a) energy envelope — decode two constant-amplitude tones through a fade and assert the summed energy stays within 1% of the constant level across the fade (equal-power curve); (b) next track shorter than the fade window → no `OpenNext` is issued and the current track plays out; (c) `OpenNext` with a decoder that fails to open → current track plays out normally.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-audio --test engine`
Expected: FAIL (missing `OpenNext` / fade behaviour).

- [ ] **Step 3: Implement the two-session mixer** in `DecodeThread::produce`: when `next_session` is present, produce from both sessions into separate chunks, apply the ramp gains, mix into `self.chunk`, then run the existing processor/tap/ring path on the mixed output. On incoming exhaustion, promote `next_session` to `session`.
- [ ] **Step 4: Run the tests to verify they pass, then the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-audio: crossfade two-session mixer", {
  body: ["Equal-power ramps over EngineConfig::fade_frames. Player pre-opens the next track; no fade at playlist end or for unknown-length tracks."],
});
```

---

### Task 5: Device-failure recovery

**Files:**
- Modify: `crates/wa-audio/src/engine.rs` (`poll_device` retry loop; `EngineEvent::DeviceRecovered`)
- Modify: `crates/wa-output-cpal/src/lib.rs` (sink restart; fall back to the default device when the configured device fails, sticky for the session)
- Modify: `crates/wa-player/src/lib.rs` (keep playing on `DeviceLost`; stop only on retry exhaustion)
- Test: `crates/wa-audio/tests/engine.rs` (fake sink)

**Interfaces:**
- Consumes: `OutputSink::start`/`stop`/`take_error` (existing); `EngineEvent::DeviceLost` (existing).
- Produces: `EngineEvent::DeviceRecovered { reason: String }` (emitted after a successful recovery); engine retry policy: backoff 100 ms doubling to 2 s, max 5 attempts; recovery re-opens the current session at the output-frame position mapped back through `position_scale` and flushes the ring.

- [ ] **Step 1: Write the failing tests** with a fake sink that fails `start` N times then succeeds: (a) recovery within a bounded time, playback resumes at the correct position (status position continues from the pre-failure value within one decode chunk); (b) 5 failures → `Error` event and playback stops; (c) device error during a crossfade → recovery re-opens the current session only.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-audio --test engine`
Expected: FAIL (no recovery behaviour).

- [ ] **Step 3: Implement the retry loop** in `poll_device` (decode thread, not the RT callback): on `take_error`, stop the sink, sleep with backoff on the decode thread, restart the sink, re-open the current session at the mapped source frame, flush. `wa-output-cpal`'s restart falls back to the default device when the configured device fails and stays on it for the session.
- [ ] **Step 4: Run the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-audio: device-failure recovery with backoff", {
  body: ["Sink restart (100ms doubling to 2s, max 5 attempts), session resync at the current position, sticky default-device fallback."],
});
```

---

### Task 6: Gapless verification (LAME delay/padding trimming)

**Files:**
- Test: `crates/wa-codec/tests/gapless.rs` (new)
- No production code expected; if trimming is not applied, fix `crates/wa-codec/src/symphonia.rs` and record it.

**Interfaces:**
- Consumes: `wa_codec::open` on `fixtures/audio/chirp_44100_stereo.mp3` (LAME-tagged) and `fixtures/audio/chirp_44100_stereo.wav` (reference PCM).

- [ ] **Step 1: First, empirically check the frame counts** (run a throwaway test or `cargo test` with a scratch test): decode both fixtures fully, print `StreamFormat::frames()` and the number of frames actually decoded for each. Expected: equal after trimming. If they differ, investigate symphonia's `initial_offset`/`final_offset` handling in `SymphoniaDecoder` before writing the test.
- [ ] **Step 2: Write the failing-then-passing test** `crates/wa-codec/tests/gapless.rs`: decode the MP3 fully; assert decoded frame count equals the WAV reference frame count; assert `StreamFormat::frames()` matches the number of frames actually decoded (both formats); assert the first and last 1 024 samples of the MP3 decode match the WAV decode within MP3 lossy tolerance (max absolute sample difference < 0.05).
- [ ] **Step 3: Run the test**

Run: `cargo test -p wa-codec --test gapless`
Expected: PASS (if Step 1 showed trimming works). If it fails, fix the trimming path in `symphonia.rs` and re-run.

- [ ] **Step 4: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-codec/tests/gapless.rs");
await d.commit("wa-codec: verify gapless trimming on LAME fixtures", {
  body: ["MP3 decode frame count equals the WAV reference after encoder delay/padding trimming."],
});
```

---

### Task 7: Streaming — `wa-net` crate and HTTP `MediaSource`

**Files:**
- Create: `crates/wa-net/Cargo.toml`, `crates/wa-net/src/lib.rs`, `crates/wa-net/src/source.rs`
- Modify: `crates/wa-codec/src/lib.rs` (`pub fn open_url(url: &str) -> Result<Box<dyn Decoder>, CodecError>`)
- Modify: `crates/wa-codec/src/symphonia.rs` (refactor `SymphoniaDecoder::open` into a shared `from_media_source` constructor; `open_url` builds an `HttpSource`)
- Modify: `crates/wa-player/src/lib.rs` (`DecoderOpener`: try plugin, then URL, then file)
- Modify: `crates/wa-app/src/commands.rs` (`play` accepts `http://`/`https://` paths)
- Test: `crates/wa-net/tests/source.rs` (local HTTP server fixture)

**Interfaces:**
- Consumes: `symphonia::core::io::MediaSource` trait; `reqwest` blocking client with rustls-tls.
- Produces:
  - `pub struct HttpSource` implementing `MediaSource`: `read(&mut self, span: &mut [u8]) -> Result<usize, SymphoniaError>`, `is_stream(&self) -> bool`, `seek(&mut self, offset: u64) -> Result<u64, SymphoniaError>`, `len(&self) -> Option<u64>`.
  - `pub fn probe(url: &str) -> Result<StreamKind, HttpError>` where `pub enum StreamKind { Seekable { length: u64 }, Live }` — decided by a Range/HEAD request: seekable when the server honours Range (`Accept-Ranges: bytes` and `Content-Length` present); live otherwise.
  - `pub enum HttpError` (thiserror): `Request(reqwest::Error)`, `InvalidUrl(String)`, `Status(u16)`.
  - `wa_codec::open_url(url: &str) -> Result<Box<dyn Decoder>, CodecError>`.

Behaviour: seekable mode fetches `Range: bytes=start-end` and supports `seek`; live mode streams sequentially, reconnects with backoff (100 ms doubling to 2 s) on drop, up to 5 attempts, then returns an error. Buffering state is reported through the existing engine events (`EngineEvent::Underrun` / `Error`); no new event variant is required.

- [ ] **Step 1: Write the failing tests** in `crates/wa-net/tests/source.rs` using a `std::net::TcpListener`-based local server: (a) Range-honouring server → `probe` returns `Seekable`, `HttpSource` decodes the WAV fixture through `MediaSourceStream` + symphonia probe; (b) Range-ignoring server → `probe` returns `Live`, sequential reads work, `seek` returns an error; (c) server that drops the connection mid-stream → live reconnect succeeds within the attempt budget; (d) server returning 500 → `probe` returns `Err(HttpError::Status(500))`, no panic.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-net`
Expected: FAIL (crate does not exist yet).

- [ ] **Step 3: Create the `wa-net` crate** and implement `HttpSource` + `probe`. Add `wa-net` to the workspace `Cargo.toml` members and `[workspace.dependencies]` (`reqwest` with `blocking`, `rustls-tls` features).
- [ ] **Step 4: Wire `open_url`** in `wa-codec` and the `DecoderOpener` URL path in `wa-player`; `play` passes URL strings through.
- [ ] **Step 5: Run the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: PASS.

- [ ] **Step 6: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-net: HTTP MediaSource with live and seekable modes", {
  body: ["Range/HEAD probe decides live vs file; live reconnects up to 5 times with backoff. wa-codec::open_url and play accept http(s) URLs."],
});
```

---

### Task 8: Extended codecs (AIFF, MKV, ADPCM) and ADR-0017

**Files:**
- Modify: `Cargo.toml` (workspace `symphonia` features: add `"mkv"`, `"adpcm"`)
- Modify: `crates/wa-codec/src/symphonia.rs` only if probing needs extension hints (it already sets `Hint` from the extension)
- Create: `fixtures/audio/chirp_44100_stereo.aif`, `fixtures/audio/chirp_44100_stereo.mkv`, `fixtures/audio/chirp_44100_stereo_adpcm.wav` (generated with ffmpeg from `chirp_44100_stereo.wav` / `.flac`)
- Create: `docs/architecture/adr/0017-opus-wavpack-deferral.md`
- Test: `crates/wa-codec/tests/codecs.rs` (new)

**Interfaces:**
- Consumes: existing `wa_codec::open`; ffmpeg at `/opt/homebrew/bin/ffmpeg` for fixture generation (generate once, commit the fixtures).

- [ ] **Step 1: Enable the symphonia features** and generate the fixtures:
  - AIFF: `ffmpeg -y -i fixtures/audio/chirp_44100_stereo.wav fixtures/audio/chirp_44100_stereo.aif`
  - MKV: `ffmpeg -y -i fixtures/audio/chirp_44100_stereo.flac -c:a copy fixtures/audio/chirp_44100_stereo.mkv` (if FLAC-in-MKV is not decoded by symphonia, fall back to `-c:a aac` and record the choice in the test).
  - ADPCM: `ffmpeg -y -i fixtures/audio/chirp_44100_stereo.wav -c:a adpcm_ima_wav fixtures/audio/chirp_44100_stereo_adpcm.wav`
- [ ] **Step 2: Write the failing tests** in `crates/wa-codec/tests/codecs.rs`: each fixture decodes fully; decoded frame count equals the WAV reference frame count; `StreamFormat` reports 44 100 Hz stereo.
- [ ] **Step 3: Run the tests**

Run: `cargo test -p wa-codec --test codecs`
Expected: PASS (features enabled). If a fixture fails to decode, fix the probe/extension hint or the fixture codec choice, then re-run.

- [ ] **Step 4: Write ADR-0017** recording the Opus/WavPack deferral: no mature pure-Rust decoder; FFI (`libopus`/`libwavpack`) rejected per dependency policy (C dependency, `unsafe` surface); revisit when symphonia adds Opus or a pure-Rust decoder matures. Status: Accepted.
- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-codec: AIFF, MKV and ADPCM support; ADR-0017", {
  body: ["symphonia mkv and adpcm features enabled. Opus and WavPack deferred (ADR-0017)."],
});
```

---

### Task 9: Tag writing

**Files:**
- Modify: `crates/wa-metadata/src/lib.rs` (`pub fn write_tags(path: &Path, tags: &Tags) -> Result<(), MetadataError>`)
- Modify: `crates/wa-app/src/cli.rs` (`Command::Tag`, `TagAction::Get`/`Set`)
- Modify: `crates/wa-app/src/commands.rs` (`tag get` prints tags; `tag set` writes)
- Test: `crates/wa-metadata/tests/write.rs` (new), `crates/wa-app/tests/` (CLI smoke)

**Interfaces:**
- Consumes: `Tags` (existing model, `crates/wa-metadata/src/lib.rs`); lofty's tag save API.
- Produces: `write_tags` reads the existing tag block, applies the supplied `Tags` as a patch (only non-default fields change; `extra` and `replay_gain` are preserved; artwork preserved), and writes it back. `TagAction::Set` flags: `--title`, `--artist`, `--album`, `--album-artist`, `--genre`, `--year`, `--track`, `--track-total`, `--disc`, `--disc-total`, `--comment`, `--composer`, `--isrc`.

- [ ] **Step 1: Write the failing tests** in `crates/wa-metadata/tests/write.rs`: (a) write a title to a copy of `fixtures/audio/tagged_44100_stereo.flac`, read back, assert title changed and all other fields unchanged; (b) write to `fixtures/audio/tagged_cover_44100_stereo.mp3`, assert artwork bytes unchanged and `REPLAYGAIN_*` preserved when present; (c) write to an untagged copy of `chirp_44100_stereo.wav` → tag block created; (d) write to a missing path → `Err`, not panic.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-metadata --test write`
Expected: FAIL (missing `write_tags`).

- [ ] **Step 3: Implement `write_tags`** (read-modify-write via lofty) and the `tag` CLI command.
- [ ] **Step 4: Run the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-metadata: tag writing and winamp-rs tag command", {
  body: ["Read-modify-write patch semantics; artwork and REPLAYGAIN_* preserved."],
});
```

---

### Task 10: Localisation

**Files:**
- Create: `crates/wa-ui/src/strings.rs`, `crates/wa-ui/locales/de.toml`
- Modify: `crates/wa-ui/src/app.rs` (`UiApp` holds a `Strings` table; `UiSettings::locale`)
- Modify: `crates/wa-ui/src/host.rs`, `crates/wa-ui/src/windows/*.rs` (window titles, transport labels, status text use `Strings::lookup`)
- Modify: `crates/wa-config/src/schema.rs` (`UiConfig::locale: Option<String>`)
- Modify: `crates/wa-app/src/commands.rs` (load locale from config into `UiSettings`)
- Test: `crates/wa-ui/tests/strings.rs` (new)

**Interfaces:**
- Consumes: `UiSettings` (existing); `UiConfig` (existing, `crates/wa-config/src/schema.rs`).
- Produces:
  - `pub enum StringId` (one variant per UI string: window titles `Equalizer`, `Playlist`, `Visualization`, `Main`; transport labels `Play`, `Pause`, `Stop`; status text).
  - `pub struct Strings` with `pub fn load(locale: &str, data_dir: &Path) -> Self` (a `data_dir/locales/<id>.toml` file overrides the embedded table; embedded English is the fallback; missing file or missing key → English) and `pub fn lookup(&self, id: StringId) -> &str`.
  - `UiSettings::locale: String` (default `"en"`).
  - `crates/wa-ui/locales/de.toml`: German translations for every `StringId` (embedded via `include_str!`).

- [ ] **Step 1: Write the failing tests** in `crates/wa-ui/tests/strings.rs`: (a) `Strings::load("en", ...)` returns English for every `StringId`; (b) `Strings::load("de", ...)` returns German for every `StringId`; (c) `Strings::load("xx", ...)` falls back to English; (d) a `data_dir/locales/de.toml` override wins over the embedded table.
- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-ui --test strings`
Expected: FAIL (missing `strings` module).

- [ ] **Step 3: Implement the string table** and wire it into `UiApp` rendering (window titles, transport labels, status text). Extract every hardcoded UI string found by grep in `crates/wa-ui/src/` into `StringId` variants.
- [ ] **Step 4: Run the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("wa-ui: localisation string table with German locale", {
  body: ["StringId table, locale files in data_dir/locales, embedded English fallback, UiConfig::locale."],
});
```

---

### Task 11: Documentation

**Files:**
- Modify: `docs/compatibility/feature-matrix.md` (crossfade, speed, device-failure recovery, multichannel, streaming, codecs, tag writing, localisation rows → implemented; Opus/WavPack → "Deferred (ADR-0017)"; replay-gain row → M6)
- Modify: `docs/project-status.md` (M7 entry; current milestone → M8)
- Modify: `README.md` (`tag` command)

- [ ] **Step 1: Update the feature matrix and project-status** per the acceptance criteria in the design; mark M7 complete with the test count from the final gate.
- [ ] **Step 2: Add the `tag` command to the README Commands block.**
- [ ] **Step 3: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("docs: M7 feature matrix, project status, README tag command", {
  body: ["Crossfade, speed, recovery, multichannel, streaming, codecs, tag writing and localisation marked implemented."],
});
```

---

### Task 12: Verification gate, whole-branch review, merge

- [ ] **Step 1: Run the full gate on the branch**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: all green.

- [ ] **Step 2: Whole-branch review** — fresh-context review of `main..m7-advanced-features` against the design doc (dispatch a reviewer with `agent: "task"` — the `reviewer` kind is broken; if it stalls, controller self-review). Fix any findings, re-run the gate.
- [ ] **Step 3: Merge into `main`** (`git merge --no-ff m7-advanced-features`), re-run the gate on `main`, delete the branch.
