# ADR-0006 — Metadata and artwork: lofty

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Upstream spreads tag handling across `Src/id3v2`, `Src/apev2`, `Src/tagz`, `Src/albumart`, `Src/Agave/Metadata` and per-plugin parsers (`in_mp3` handles ID3v1/ID3v2, Lyrics3, Xing/LAME; `in_flac`/`in_vorbis` handle Vorbis comments; `in_mp4` handles `ilst`). The rewrite needs one metadata surface for the library, playlist titles, and artwork.

Verified on 2026-12-20: lofty 0.26.0 (MSRV 1.89) reads and writes ID3v1/ID3v2, APEv1/v2, Vorbis comments (FLAC/Ogg/Opus/Speex), MP4 `ilst`, RIFF INFO, AIFF text chunks, Lyrics3, plus DSF/DFF/MPC/WavPack tags, and exposes pictures.

## Decision

- `wa-metadata` wraps **lofty** behind a small, stable API: `read_tags(path) -> Tags`, `read_artwork(path) -> Vec<Artwork>`, `write_tags(path, &Tags)`.
- Normalisation rules (ours, not lofty's): UTF-8 strings, trimmed, empty values dropped, multi-value fields preserved as ordered lists, unknown frames preserved in a side map for round-tripping.
- Artwork policy: embedded pictures first (front cover preferred), then folder art (`cover.jpg`, `folder.png`, `albumart.jpg`, …), then library cache; artwork blobs are stored in the library database with a content hash.
- Tag writing is opt-in and never happens implicitly during indexing.
- `tagz` (upstream's tag query/expression engine) is **not** reimplemented; library search uses SQL/FTS5 (ADR-0009).
- Duration/bitrate/sample-rate come from the codec layer (`wa-codec`), not from tags, to avoid conflicting sources of truth; tag-provided values are used only as fallback.

## Consequences

- One metadata implementation for all formats with read *and* write support.
- lofty's per-format quirks are documented in its modules; our normalisation layer keeps the library schema simple.
- Formats lofty can tag but symphonia cannot decode (Opus, WavPack, DSF) still appear in the library with metadata; playback availability is reported separately.
- MSRV is pinned at 1.89 by this dependency.

## Alternatives considered

- **`id3` + `mp4ameta` + `ogg` crates** — smaller per-format deps, but three APIs and inconsistent artwork handling. Rejected.
- **symphonia's metadata** — read-only and partial; insufficient for a library. Rejected.
- **`taglib` via FFI** — C++ dependency and build complexity. Rejected.
