# ADR-0017 — Opus and WavPack are deferred

- **Status:** Accepted
- **Date:** 2026-12-25

## Context

M7 extends the decoding stack with AIFF, Matroska and ADPCM
(ADR-0004 picks symphonia as the decoding stack). Two widely used
lossy codecs are still missing: Opus and WavPack.

- **Opus** is the dominant streaming codec (WebRTC, games, modern
  streaming servers) and a common tag-supported format for lossy
  files. symphonia 0.6 has no Opus decoder.
- **WavPack** is a lossless codec with a wide desktop following and
  good compression. symphonia 0.6 has no WavPack decoder.

The dependency policy of this project keeps the decoding stack
pure Rust: no C libraries, no FFI, no `unsafe` outside the wa-ui
host module and `wa-plugin-host`.

## Decision

- **Opus and WavPack are not supported in M7.** The decoder stack
  stays symphonia plus the formats symphonia covers: WAV, FLAC, Ogg
  Vorbis, MP3, AAC/ALAC in MP4, AIFF, Matroska and ADPCM.
- **No FFI fallback.** `libopus` and `libwavpack` are rejected:
  they add a C build dependency, an `unsafe` surface and platform
  packaging work, which the dependency policy forbids for the
  decoding path.
- **Revisit when symphonia gains the codecs, or a mature pure-Rust
  decoder appears.** A pure-Rust Opus decoder (a `symphonia-codec-opus`
  crate or a standalone one) would be adopted the same way ADPCM and
  FLAC were. WavPack follows the same rule.

## Consequences

- A file in Opus or WavPack is reported as unsupported
  (`CodecError::Unsupported`), not mis-decoded. The `probe` command
  names the container and codec, so the user learns why.
- Streaming servers that only offer Opus cannot be played; the
  streaming path (M7) inherits the same limit, because the HTTP
  source hands the stream to the same decoder stack.
- The feature matrix lists Opus and WavPack as "Deferred (ADR-0017)"
  instead of claiming support.

## Alternatives considered

- **`libopus` / `libwavpack` through FFI** — full support, but a C
  dependency, an `unsafe` surface outside the allowed crates and
  cross-compilation work for every target. Rejected by the
  dependency policy.
- **A partial, hand-written Opus decoder** — Opus is a full codec
  (CELT, SILK, hybrid mode, in-band FEC). A partial implementation
  would decode some files incorrectly, which is worse than an honest
  "unsupported". Rejected.
- **Waiting for the next symphonia release** — the decision stands
  until an upstream decoder exists; nothing in the current code
  depends on it.
