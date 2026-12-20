# ADR-0004 — Decoding stack: symphonia

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

The rewrite needs MP3, WAV, FLAC, Ogg Vorbis, AAC and ALAC for the vertical slice, plus a path for additional formats later. Upstream uses per-format plugins, several backed by C libraries (mpg123, Intel IPP, libvorbis, libFLAC, FAAC-style AAC, libmp4v2). A Rust rewrite should avoid C toolchains and `unsafe` FFI where a maintained pure-Rust option exists, but must not silently drop formats users rely on.

Verified on 2026-12-20: symphonia 0.6.1 (MSRV 1.85) supports containers AIFF, CAF, ISO/MP4, MKV/WebM, OGG, WAV and codecs AAC-LC, ADPCM, ALAC, FLAC, MP1/MP2/MP3, PCM, Vorbis, with gapless support flagged for WAV/AIFF/OGG/FLAC/ALAC/MP3/ADPCM and accurate seek. It does **not** decode Opus, WavPack, APE, MPC, WMA, DSD or tracker modules.

## Decision

Use **symphonia** behind our own `Decoder` trait in `wa-codec`:

- Features enabled: `mpa` (MP1/2/3), `flac`, `ogg`, `vorbis`, `isomp4`, `aac`, `alac`, `wav`, `pcm`, `adpcm`, `aiff`, `mkv`, plus metadata features (`id3v2`, `id3v1`, `ape`) as needed. SIMD optimisations stay at defaults.
- Probing: content-first (symphonia probe), extension as a hint; the resolved format is reported in errors.
- `Decoder::format()` reports exact frame count where the container provides it; the engine uses it for gapless and for duration.
- Gapless correctness for MP3 is **not assumed**: M7 verifies LAME delay/padding behaviour against fixtures and, if necessary, trims explicitly from parsed LAME/Xing headers.
- Formats outside symphonia (Opus, WavPack, tracker modules) get an explicit ADR when their milestone arrives; each is either FFI-backed in an isolated crate or documented as unsupported. No silent gaps.

## Consequences

- Pure Rust decoding for the core formats: no C build, no `unsafe` in our code, simple cross-compilation.
- Known gaps (Opus, WavPack, modules) are visible in the compatibility matrix rather than hidden.
- We own the `Decoder` trait, so an FFI backend can be added later without touching the engine.
- Symphonia's API is stable but not semver-guaranteed across all features; pin the minor version and review changelogs on update.

## Alternatives considered

- **FFI to mpg123/libFLAC/libvorbis/libmp4v2** — matches upstream exactly and covers more formats, but adds C toolchains, cross-compilation complexity, `unsafe` surface and per-platform build scripts. Rejected for the core set; remains an option for gaps.
- **`rodio`** — convenient, but it owns the decode→output pipeline we must control (ADR-0003). Rejected.
- **Hand-written decoders** — unjustifiable effort and risk for MP3/AAC.
