# ADR-0001 — Project separation and clean-room implementation

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

The upstream repository (`alexfreud/winamp`, branch `community`) is licensed under the Winamp Collaborative License 1.0 (`LICENSE.md`). The licence permits viewing, studying and *private* modification, but forbids distributing modified versions, forking, and sublicensing; contributions are assigned to Winamp; trademarks are not licensed (§13). The project brief additionally requires the original repository to stay intact and the rewrite to live in a clearly separated workspace.

## Decision

1. The rewrite lives in a **separate repository** (`winamp-rs`), never inside the upstream tree. The upstream checkout is treated as read-only reference material; no file in it is created, modified or deleted.
2. **No upstream code is copied or translated.** Behaviour is reimplemented from observed interfaces, file formats and documentation. Documentation cites upstream paths as evidence, never as a source of code.
3. **No upstream assets are shipped**: skins, bitmaps, icons, resource files, localisation strings, and prebuilt binaries (e.g. `Src/gracenote/*.dll`) stay out of the rewrite. Test fixtures are synthesized (generated audio, generated playlists).
4. Crate and binary names use a neutral `wa-` prefix internally and **must be renamed before any public distribution**; no Winamp logos or trademarks appear in shipped artifacts.
5. Development stays private, consistent with the licence's private-use grant.

## Consequences

- Every "how does Winamp do X" question is answered by reading upstream and writing new code — slower than translation, but the only licence-safe path.
- Behavioural fidelity is documented (see `docs/compatibility/feature-matrix.md`) so the rewrite can be validated without copying.
- If the project is ever published, a legal review is required first; the licence does not grant distribution rights for derivative works.

## Alternatives considered

- **Fork upstream and port in place** — violates the licence's no-fork/no-distribution terms and the brief's separation rule. Rejected.
- **Vendor upstream sources as a reference tree inside the rewrite repo** — creates licence contamination and invites accidental translation. Rejected; upstream is referenced by path in documentation only.
