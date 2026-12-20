# ADR-0011 — Skin format support: classic first, modern subset

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Two skin systems exist upstream, both with source available:

1. **Classic (Winamp 2.x)** — `.wsz`/`.zip`/`.wal` archives unpacked with minizip (`Src/Winamp/Skins.cpp`), `pledit.txt` (playlist colours/fonts) and `viscolor.txt` (visualisation palette), plus BMP sprite sheets referenced by name (`main`, `cbuttons`, `titlebar`, `playpaus`, `posbar`, `volume`, `balance`, `monoster`, `shufrep`, `text`, `numbers`, `nums_ex`, `gen`, `genex`, `eqmain`, `eq_ex`, `pledit`, …). Geometry and hit-testing live in `draw*.cpp` and `skinWindow.cpp`.
2. **Modern (Wasabi XML)** — `WasabiXML` documents (`skin.xml` + `xml/*.xml`) rendered by `Src/Wasabi/api/skin` (`SkinParser`, skin items/elements/fonts/filters, ~90 widget classes) on the Wasabi window system, **plus Maki scripts** (`.m` sources and compiled `.maki` bytecode) bound to GUI objects through `Src/Wasabi/api/script`.

Reproducing modern skins faithfully therefore requires a Maki VM and a widget-binding layer — a project larger than the audio engine.

## Decision

- **Classic skins: full fidelity (M5).** `wa-skin` reads `.wsz`/`.zip`/`.wal` archives (deflate, case-insensitive entry lookup, path-traversal rejection), decodes BMPs, builds a sprite atlas, parses `pledit.txt`/`viscolor.txt`, and exposes the classic layout model (main window, equalizer, playlist editor) with region masks expressed as alpha.
- **Our default skin ships in the classic format**, authored by us (no upstream assets — ADR-0001).
- **Modern skins: documented subset (M5+).** Static `WasabiXML` layout, images, colours and fonts for the elements we implement; scripts are ignored with a visible warning. A skin that depends on Maki for essential behaviour is reported as unsupported rather than rendered incorrectly.
- **Maki VM: out of scope** (non-goal in the feature matrix).
- Runtime skin switching must not interrupt playback; skin parsing happens on a worker thread and swaps atomically.

## Consequences

- The recognisable classic Winamp look is achievable and testable against reference screenshots.
- Modern-skin users get a partial experience, clearly labelled; "Winamp Modern"/Bento fidelity is not claimed.
- Two skin models to maintain; the classic model is authoritative for the default UI.
- Security: archive and image parsing are untrusted input — path traversal, zip bombs and malformed BMPs need explicit handling and fuzzing (M5/M8).

## Alternatives considered

- **Classic skins only** — simplest and honest, but loses the modern look entirely. Rejected in favour of a documented subset later.
- **Full modern skin support including Maki** — a VM plus widget bindings plus layout engine; disproportionate to the audio-focused goals and a schedule risk. Rejected.
- **A new, native skin format only** — clean, but breaks the compatibility objective that motivates the project. Rejected; the classic format *is* our native format.
