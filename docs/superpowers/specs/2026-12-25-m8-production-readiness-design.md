# M8 — Production readiness: design

- **Date:** 2026-12-25
- **Status:** approved in conversation (own use · macOS-first · `rustamp` · private CI remote · accessibility subset (b))
- **Plan:** `docs/superpowers/plans/2026-12-25-m8-production-readiness.md`

## Intent

Seven milestones produced a working rewrite: it plays local files and HTTP
streams, decodes the common formats, skins itself, writes tags and passes
529 tests. It is not yet something to install and rely on every day. M8 turns
it into that: a named, packaged, installable `rustamp` that runs on macOS and
is verified on Windows and Linux, with the audio path's guarantees proven
rather than assumed, the untrusted parsers fuzzed, and the reachable attack
surfaces reviewed.

The audience is one person: the project owner, on their own machines. That
single fact removes the public-release machinery (legal review, notarization,
a public rename, three-platform installers) and leaves the engineering that
makes the thing trustworthy.

## Goals

1. `rustamp` installs and launches on macOS as `Rustamp.app` (generated icon,
   `Info.plist`, ad-hoc signature), with a DMG; the Windows zip and the Linux
   tarball are produced by the same build and land in the GitHub release.
2. The user-visible name is `rustamp` everywhere — binary, CLI, bundle,
   directories, window title, manual — and the existing `winamp-rs` data
   directories are migrated once, without losing the owner's config or
   library.
3. CI on the owner's private remote is the gate: the three-OS matrix, MSRV
   and `cargo deny` all blocking, plus a benchmark job with a regression
   gate and a fuzzing job.
4. The allocation proof covers the real-time callback path itself — the body
   the sink runs on the audio thread — with the WSOLA stage and the
   crossfade mixer active in the chain. The WSOLA and the mixer stay on the
   decode thread, where allocation is allowed by design.
5. Fuzz targets exist for every parser that takes untrusted bytes and run
   clean over an agreed budget. Where a parser is only reachable through a
   file path, a bytes-level entry point is added for it.
6. A written security review of the reachable surfaces ends with every
   finding either fixed or recorded as an accepted risk.
7. The M7 features survive the situations they were never tested in: a
   long-running stream, a device that dies during a crossfade, and tag
   writing to read-only media.
8. The reachable accessibility subset: keyboard control of the transport,
   macOS "Reduce Motion" honoured, and a focus order that follows the
   classic layout.
9. The documentation matches the behaviour: a CLI manual, an install guide,
   and a `docs/project-status.md` whose claims are each backed by a test or a
   recorded manual check.

## Non-goals

- Public distribution: no legal review, no trademark clearance, no public
  rename of the crate namespace.
- Notarization, Developer ID signing, a `pkg` installer, Sparkle-style
  auto-update.
- Windows and Linux *installers* (NSIS/MSI, AppImage/Flatpak/Nix flake).
  Portable artifacts only.
- Tracker-module and MIDI codecs; remote playlists. Both are deferred to M9
  with a decision recorded.
- A macOS accessibility (AX) tree for the canvas; VoiceOver support.
- Telemetry, crash reporting to a server, update checking.
- The owner creating the remote: they push, the work here assumes a private
  GitHub repository they own.

## Anti-goals

What would make this milestone a failure even if the checklist were ticked:

- A packaging story that produces an artifact which does not install or
  launch on the target machine. Every artifact is opened and run before the
  milestone closes.
- "Benchmarks exist" without a gate that fails on a regression.
- Fuzz targets that only ever reach the happy path, or a budget so short
  that no crash could ever be found.
- Any upstream asset, logo or trademark in a shipped artifact (ADR-0001).
- An audio-path regression: allocation, a lock, logging or blocking IO in
  the callback, or a change that makes the decode thread do the DSP.

## Constraints

- MSRV 1.89, edition 2024, strict clippy (`all` + `pedantic`), `#![forbid(unsafe_code)]`
  except the `wa-ui` host module and `wa-plugin-host`.
- Clean-room: no upstream code or assets; behaviour is reimplemented from
  observed interfaces and formats (ADR-0001).
- Real-time invariants: the callback only pops the ring; DSP, the WSOLA and
  the resampler run on the decode thread.
- Dependencies are additive only with a policy that `cargo deny` accepts.
- The upstream tree stays read-only; this repository is the only place code
  is written.

## Approaches considered

### Scope of the milestone

| Approach | What it buys | What it costs |
|---|---|---|
| Distribution only | An installable app fastest; assurance stays where it is | The known gaps (fuzzing, the allocation proof, the review) rot unnoticed |
| Assurance only | Trustworthy, but still nothing to install | The owner keeps building the release themselves |
| **Distribution + the cheap assurance essentials (chosen)** | An installable app *and* the two checks that rot silently (the allocation proof over the callback path, the fuzz targets); the security review as a written review | Completeness features (trackers, remote playlists) slip to M9 |

### How Windows and Linux get proven

| Approach | What it buys | What it costs |
|---|---|---|
| **A private GitHub remote (chosen)** | The existing three-OS matrix actually runs; Windows is proven at runtime, not just at compile time; the benchmark gate needs a CI to live in | The code sits on GitHub's servers; the owner creates the repository |
| Local cross-checks only (Docker for Linux, mingw for Windows) | Nothing leaves the machine | Windows is compile-verified only, forever |
| macOS only | Cheapest | "Works on Windows and Linux" stays a claim, not a fact |

A private repository does not distribute anything: the tree contains no
upstream code, no upstream assets and no trademarks, so the licence's
private-use grant is untouched (ADR-0001).

### Packaging shape

| Approach | What it buys | What it costs |
|---|---|---|
| **macOS-first, portable artifacts elsewhere (chosen)** | A real `.app` where the owner works; a zip and a tarball that run today | Windows and Linux have no installer; "install" means "unzip" |
| Three-platform installers (NSIS/MSI, AppImage/Flatpak/Nix) | A uniform install story | Weeks of tooling for platforms the owner does not mostly care about |
| No packaging, `cargo install` only | Almost no work | No icon, no bundle, no Launch Services entry — not the experience the milestone is for |

### Accessibility

| Approach | What it buys | What it costs |
|---|---|---|
| Out of scope, documented | Nothing | The owner may want reduced motion and keyboard control |
| **The reachable subset (chosen)** | Keyboard transport control, Reduce Motion honoured, a sensible focus order | The canvas still says nothing to a screen reader, and the docs say so |
| A full AX tree | VoiceOver can read the window | A winit/wgpu-to-AX bridge; poor value for a private player |

## The parts of the how, as decided

### Identity and the rename

- The binary is `rustamp` (`crates/wa-app/Cargo.toml`'s `[[bin]]`), and the
  CLI reports `rustamp` in `--help` and `--version`.
- The internal crates keep their `wa-` names: nothing in a private release
  needs that churn, and ADR-0001's rename requirement only bites on public
  distribution.
- The platform directories come from `directories::ProjectDirs::from("dev",
  "rustamp", "rustamp")`; the environment overrides become
  `RUSTAMP_CONFIG_DIR`, `RUSTAMP_DATA_DIR` and `RUSTAMP_CACHE_DIR`.
- **Migration**: the legacy directories are the same
  `directories::ProjectDirs::from("dev", "winamp-rs", "winamp-rs")` call on
  the running platform — `~/Library/Application Support/dev.winamp-rs.winamp-rs`
  on macOS, `~/.config/winamp-rs` on Linux, `%APPDATA%\winamp-rs` on Windows.
  On startup, for each of the three pairs (config, data, cache), if the new
  directory does not exist and the legacy one does, the legacy directory is
  moved to the new location: a rename when both are on the same filesystem,
  a copy-and-remove otherwise. A failure is reported and the legacy
  directory is left untouched. The old environment overrides are renamed
  rather than migrated — the manual says so.
- The window title, the manual and the release notes say `rustamp`.

### Which strings carry which name

The rule is *identity versus description*. Everything that names the
application is `rustamp`; everything that names an upstream format or file
stays, because it describes compatibility rather than claiming the name.

| String | Becomes |
|---|---|
| Binary, `[[bin]]` name, bundle executable | `rustamp` |
| CLI `--help`/`--version` program name | `rustamp` |
| CLI `--about` text | "Rust reimplementation of the Winamp desktop player" (kept: it describes what the program is) |
| `version`/`doctor` output prefix | `rustamp` |
| Log line prefix | `rustamp:` |
| Log environment variable | `RUSTAMP_LOG` (was `WINAMP_RS_LOG`) |
| Window title (both locale tables) | `rustamp` |
| Directory overrides | `RUSTAMP_CONFIG_DIR`, `RUSTAMP_DATA_DIR`, `RUSTAMP_CACHE_DIR` |
| `config import-winamp` and `winamp.ini` | kept: they name the upstream file the command reads |
| Internal crate names (`wa-*`) | kept: not user-visible, and ADR-0001's rename requirement only bites on public distribution |

The artifacts carry `README.md` and `NOTICE.md` — not a licence file, because
the project is `UNLICENSED` and `publish = false`; the notice states that the
build is private, contains no upstream code or assets, and lists the
dependency licences that `deny.toml` admits.

### Packaging

**macOS** — `Rustamp.app`:

```
Rustamp.app/Contents/MacOS/rustamp        the release binary
Rustamp.app/Contents/Info.plist            CFBundleName Rustamp,
                                           CFBundleIdentifier dev.rustamp.rustamp,
                                           CFBundleExecutable rustamp,
                                           CFBundleIconFile AppIcon,
                                           LSMinimumSystemVersion 13.0,
                                           NSHighResolutionCapable true
Rustamp.app/Contents/Resources/AppIcon.icns
Rustamp.app/Contents/PkgInfo              APPL????
```

The bundle is ad-hoc signed (`codesign --sign -`) so the binary keeps its
identity across launches; a locally built app is not quarantined, so no
Gatekeeper prompt appears. The DMG is built with `hdiutil` and contains the
app plus a symlink to `/Applications`.

Launch Services starts the bundle with no arguments, so **`rustamp` with no
subcommand starts the desktop interface**. The CLI contract changes
accordingly: a bare `rustamp` is no longer a usage error, and the manual and
the `--help` text say so. Every existing subcommand keeps its behaviour, and
`rustamp --help` still lists them.

**Windows** — `rustamp-<version>-windows-x86_64.zip` with `rustamp.exe`,
`README.md` and the licence notices. The binary is built with the static CRT
(`-C target-feature=+crt-static`) so it runs on a machine without the Visual
C++ redistributable.

**Linux** — `rustamp-<version>-linux-x86_64.tar.gz` with the binary and the
same README. The README states the runtime dependency (ALSA) plainly.

### The icon

Generated, not drawn by hand and never copied: a small Rust tool renders a
neutral mark with `tiny-skia` into PNGs at the required sizes, `iconutil`
wraps them into `AppIcon.icns`, and the same tool writes a multi-resolution
`.ico` for Windows. The mark is abstract — a level meter over a rounded
square — and carries no Winamp trademark or upstream artwork.

### CI

`.github/workflows/ci.yml` keeps its three-OS matrix; every job builds with
`--locked`, and the MSRV and `cargo deny` jobs stop being `continue-on-error`
once they are green on the owner's remote. Two jobs are added:

- **benchmarks**: `cargo bench` with the criterion baseline stored through
  `cargo-criterion`, which fails the job when a benchmark regresses past the
  agreed threshold.
- **fuzzing**: `cargo fuzz run <target> -- -runs=<budget>` for each target on
  Linux, with the seed corpus checked in.

A second workflow builds the three artifacts when a `v*` tag is pushed and
attaches them to the GitHub release.

**The remote is the owner's step.** The owner creates the private repository
and pushes `main`; the plan assumes it exists by the time the CI tasks are
verified. Until the first run, the CI deliverables are the workflow files
themselves, and the acceptance for the CI work is a green first run on all
three operating systems.

**MSRV.** 1.89 stays the declared floor. If the dependency set turns out not
to build on it — it has never been proven — the milestone raises the
declared `rust-version` to the version that does and records the change in
the status document. It does not open a dependency-downgrade project.

### The allocation proof

The criterion names the *real-time callback path*, so that is what is
asserted. Today `crates/wa-audio/tests/no_alloc.rs` asserts over the whole
driven chain — session produce, ring push, ring pull — at speed 1.0, where
the WSOLA is bypassed. The WSOLA allocates per window and the crossfade
mixer runs on the decode thread; both are allowed to allocate there, so
neither is inside the asserted region.

M8 therefore:

1. Extracts the body the sink runs on the audio thread out of the cpal
   callback closure, so the shipped code — not a copy of it — is what the
   test drives.
2. Asserts that this body allocates nothing, while the chain that feeds it
   runs with the WSOLA active (speed 1.25) and a crossfade in progress.

The stages that feed the ring keep their own proofs; the new test is the one
that covers the criterion.

### Fuzzing

`cargo-fuzz` targets for the parsers that consume untrusted bytes. Three of
them are only reachable through a file path today, and the playlist parser
picks its format from the file extension, so M8 adds the bytes-level entry
points the targets need:

| Target | Entry point | Added in M8 |
|---|---|---|
| `skin_archive` | `wa_skin::Archive::open(bytes)` | — (exists) |
| `skin_sprites` | `wa_skin::Archive::open(bytes)` then the BMP decoder for every entry | — |
| `skin_modern` | the modern (XML) skin parser | — |
| `metadata` | `wa_metadata::read_bytes(bytes)` | yes |
| `playlist` | `wa_playlist::parse_bytes(bytes, format)` | yes, with an explicit `Format` |
| `media_decode` | `wa_codec::open_bytes(bytes)` | yes |

`wa_codec::open_bytes` wraps the bytes in a `Read + Seek` source with a
known length — the same `MediaSource` contract `wa-net` already implements —
so the container detection and the decoders are exercised without a file.

The HTTP surface is not fuzzed: `wa-net` performs real network IO with no
injection point, and the bytes it delivers are exactly the bytes
`media_decode` already fuzzes. It is covered by the security review and the
existing tests instead.

Each target keeps a seed corpus of the committed fixtures plus the
malformed inputs the tests already use. The budget is a minute per target
per pull request and an hour per target nightly.

### The security review

`docs/security/m8-review.md` reviews the surfaces the owner can actually
reach: the skin archive parser (zip bombs, path traversal, oversized
entries), the metadata reader (lofty), the playlist parsers, the HTTP client
(redirects, TLS, unbounded bodies), the plugin loader (loading native code
from a directory the owner controls), the config writer and the tag writer
(partial writes on a full disk). Every finding is fixed or written down as an
accepted risk with its reason.

### Robustness

- **A long-running stream**: a local server that stalls, drops and resumes;
  the reconnect budget holds, the buffer does not grow without bound, and the
  position stays correct across the reconnect.
- **A device that dies during a crossfade**: the recovery resynchronises the
  incoming track and the crossfade state survives; the track is not played
  twice.
- **Read-only media**: `write_tags` on a read-only file fails cleanly, with
  no truncated file left behind.

### Accessibility (the reachable subset)

- **Keyboard, mostly already there**: `handle_keyboard` in
  `crates/wa-ui/src/host.rs` already binds space to play/pause, the arrow
  keys to seeking and volume, and `z x c v b s r` to previous, play, pause,
  stop, next, shuffle and repeat. M8 verifies those bindings against the
  manual and covers them with tests.
- **Focus**: the UI has no focus concept at all today, so "reachable in the
  classic layout order" means new state. M8 adds the minimum that makes the
  claim true: `Tab` and `Shift+Tab` cycle a focus ring over the main
  window's interactive widgets in the classic layout order, `Enter` activates
  the focused widget, and the canvas draws a visible focus rectangle. The
  ring covers the main window only; the other windows keep their existing
  behaviour.
- **Reduce Motion**: the host reads the macOS accessibility setting through
  `objc2-app-kit` (a licence-clean binding, no `unsafe` in this crate) and
  freezes the title marquee and the spectrum analyser when it is on; the
  setting is off elsewhere.
- **Documented limit**: the window is a canvas, so a screen reader cannot
  read it. The manual says so.

### Documentation

- `docs/manual/cli.md` — every command and flag, verified against the
  built binary.
- `docs/manual/install.md` — how to build, install and uninstall `rustamp`
  on each platform.
- `docs/project-status.md` — the M8 row, with the verified test count and the
  manual checks recorded.

## Open decisions the plan settles

- The focus ring's widget list and order (the plan fixes it against the
  classic layout) and the key that activates a focused widget.
- The icon's geometry and colours (the plan fixes the tool's API; the mark
  itself is the builder's to draw within the neutral constraint).
- The benchmark regression threshold and the comparison method.
- The fuzz budget numbers per job.
- The exact contents of `NOTICE.md`.

## Decisions the builder check forced, recorded here

The design was checked against the repository by a fresh reader before this
version. Nine questions came back; all nine are settled above: the fuzz
entry points and the bytes-level APIs they need (four targets corrected to
six, the HTTP target dropped), the scope of the allocation proof, the
missing remote, the bundle's launch behaviour, the absent focus model, the
MSRV rule, the naming rules, and the migration's platform coverage.

## What's left to the builder

- The implementation of every item above, in the order the plan gives.
- No decision in this document depends on an answer the owner has not
  already given.
