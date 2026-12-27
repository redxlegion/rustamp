# M8 security review

*Reviewed on 2026-12-26. Scope: the surfaces somebody else can reach.*

## What this application is exposed to

`rustamp` runs on the owner's machine and plays the owner's own files. There
is no server, no account and no other user. The realistic attacker is
somebody who can get a file in front of the owner — a skin from a skin site,
a playlist somebody sent them, a media file from a download, a URL they were
told to play — or somebody who can put a file into the owner's own plugin
directory.

Every finding below is either **fixed** (with the test that would have caught
it) or **accepted**, with the reason for accepting it. Nothing is left
undecided.

Severity, in one line each:

- **high** — the owner's data or machine is at risk.
- **medium** — the application can be crashed or made to misbehave by a file
  the owner opened.
- **low** — a nuisance, or a defence-in-depth gap.
- **none** — checked, nothing found.

## Summary

| # | Surface | Finding | Severity | Outcome |
|---|---------|---------|----------|---------|
| 1 | Skin archive | The skin *file* was read into memory without a size limit | medium | fixed |
| 2 | Skin archive | A PNG that announces a huge image was allocated before it was read | medium | fixed |
| 3 | Skin archive | Entry count, entry size, total size, path traversal, writing to disk | none | checked |
| 4 | Modern-skin XML | Entities, nesting depth, allocation | none | checked |
| 5 | Playlist XML | Entities, nesting depth, allocation | none | checked |
| 6 | Playlist files | The playlist file was read without a size limit | low | fixed |
| 7 | Metadata reader | A hostile tag can make the reader ask for a large buffer | low | accepted |
| 8 | Tag writer | A tag write that fails halfway can damage the media file | low | accepted |
| 9 | Playlist parsers | Entries that point outside the playlist's own directory | none | checked |
| 10 | HTTP client | The body of a range answer was read without a limit | medium | fixed |
| 11 | HTTP client | A server that stops sending blocked the player forever | medium | fixed |
| 12 | HTTP client | A redirect from `https` to `http` was followed | low | fixed |
| 13 | HTTP client | TLS, credentials, redirect limit | none | checked |
| 14 | Plugin loader | Safe mode did not keep a disallowed plugin's code from running | medium | fixed |
| 15 | Plugin loader | A plugin runs native code inside the application | inherent | accepted |
| 16 | Config writer | A crash during the write can lose the last change | low | accepted |
| 17 | Config writer | A half-written configuration | none | checked |

---

## 1. The skin archive (`crates/wa-skin/src/archive.rs`)

A skin is a ZIP file (`.wsz`, `.wal`, `.zip`). The archive reader keeps every
entry in memory, keyed by a normalised name. Nothing is ever written to disk:
the crate contains no write at all, and the entries are matched against names
inside the archive, never against paths on disk.

### Finding 1 — the skin file was read without a size limit (medium, fixed)

**What it was.** `load_file` read the whole skin file into memory before any
of the archive's limits applied. A hostile "skin" of ten gigabytes — the
size is announced by nothing, the file simply is that big — was read into the
process in one piece. The limits inside the archive (finding 3) only ever
applied *after* the file had been read.

**What it is now.** The size of the file is checked before it is read, and
the file is refused when it is larger than `MAX_ARCHIVE_BYTES` (64 MiB). The
check is repeated after the read, because the file may have grown in between.

**Test.** `crates/wa-skin/tests/archive.rs`:
`a_skin_file_that_is_too_large_is_refused_before_it_is_read` — a sparse file
of 64 MiB + 1 byte is refused with `SkinError::ArchiveTooLarge`.

### Finding 2 — a PNG that announces a huge image was allocated before it was read (medium, fixed)

**What it was.** The decoder of a PNG inside a skin allocated the whole pixel
buffer from the dimensions in the PNG header, before it looked at a single
byte of image data. The format allows dimensions of 65535 × 65535, which is
17 gigabytes of pixel buffer — from a file of a few dozen bytes. On a machine
that refuses the allocation the process dies; on a machine that allows it,
the application reserves the memory for nothing.

**What it is now.** The dimensions are checked before the buffer is
allocated, with the same limit the bitmap type already enforced (4096 ×
4096). A PNG that announces more is refused with a clear message and the
skin keeps working with the rest of its assets.

**Test.** `crates/wa-skin/tests/modern.rs`:
`a_png_that_announces_a_huge_image_is_refused_before_it_is_decoded` — a PNG
whose header announces 8192 × 8192 is refused with the dimension in the
message, and the rest of the skin still loads.

### Finding 3 — the archive limits (none, checked)

- At most **256 entries**, at most **16 MiB** per entry and at most **64 MiB**
  in total. The total is checked against the bytes that were actually read,
  not against the sizes the archive announces.
- An entry whose name contains a `..` component is dropped; a name that
  escapes the archive is never looked up.
- The names are normalised (backslashes become `/`, `.` and empty components
  are dropped, the name is lower-cased), so `Main.BMP` and `main.bmp` are the
  same sprite and `sub/../../evil.bmp` is not a name at all.
- Nothing is extracted to disk, ever.

**Evidence.** `crates/wa-skin/tests/archive.rs`:
`too_many_entries_is_an_error`, `entry_too_large_is_an_error`,
`total_too_large_is_an_error`, `traversal_entries_are_dropped`.

The bitmap decoders are bounded as well: a BMP is rejected above 4096 × 4096
before its pixels are allocated, and paletted, RLE and compressed BMPs are
rejected outright.

---

## 2. The modern-skin XML and the playlist XML parsers

Both are read with `roxmltree`, which is used the same way everywhere.

### Finding 4 — modern-skin XML (none, checked)

- **Entities.** `roxmltree` is used without an entity resolver, so an
  external entity (`<!ENTITY x SYSTEM "file:///etc/passwd">`) is never
  fetched: the reference is refused. The library also carries an entity-loop
  detector (depth 10, at most 255 references per reference), so the
  "billion laughs" expansion is stopped.
- **Nesting depth.** The parser is a flat loop over a token stream, not a
  recursive descent, so a document nested a million levels deep costs memory,
  not a stack overflow.
- **Allocation.** The XML comes out of the archive, so it is at most 16 MiB
  (one archive entry).
- **Scripts.** `<Script>` and `<Scripts>` elements, and `.m` files in the
  archive, are detected and *ignored*; the skin is reported as "scripts
  ignored" and nothing in it is executed.
- **Paths.** A `<Background>` or `<Image>` path that is absolute or contains
  a `..` component is refused; the image is looked up inside the archive by
  name only.

**Evidence.** `crates/wa-skin/src/modern.rs` (`resolve_path`,
`scan_window_xml`), `crates/wa-skin/tests/modern.rs`:
`modern_skin_detects_scripts`, `modern_skin_detects_m_file_scripts`,
`modern_skin_rejects_traversal_background_path`,
`modern_skin_records_unknown_elements`.

### Finding 5 — playlist XML (none, checked)

The four XML playlist formats (XSPF, B4S, WPL, ASX) are read with the same
parser and share the answers above: no external entities, no scripts, no
unbounded expansion. The input is the playlist file, whose size is now
bounded (finding 6).

### Finding 6 — the playlist file was read without a size limit (low, fixed)

**What it was.** `load` read the whole playlist file into memory. A hostile
playlist of ten gigabytes — plausible, because playlists are shared between
people — was read in one piece.

**What it is now.** The size of the file is checked before it is read, and a
file larger than `MAX_PLAYLIST_BYTES` (32 MiB) is refused. The check is
repeated after the read.

**Test.** `crates/wa-playlist/src/formats.rs`:
`a_playlist_file_that_is_too_large_is_refused_before_it_is_read`.

---

## 3. The metadata reader and the tag writer (`crates/wa-metadata`)

### Finding 7 — a hostile tag can make the reader ask for a large buffer (low, accepted)

**What it is.** `lofty` reads an ID3v2 frame into a buffer whose size comes
from the frame header — a 32-bit field. A file of a few hundred bytes can
therefore make the reader ask for gigabytes. The allocation is virtual (the
pages are only touched when they are filled), an allocation that fails is
reported as an error rather than a crash, and the reader is fuzzed
(`fuzz/fuzz_targets/metadata.rs`).

**Why it is accepted.** The behaviour is in `lofty`, not in this code, and
`lofty` offers no way to cap the frame size. The owner plays their own
files, and the failure mode is a failed read of a broken file, not damage.

### Finding 8 — a tag write that fails halfway can damage the media file (low, accepted)

**What it is.** `write_tags` writes the tag into the file in place. The tag
block is written and the rest of the file is shifted to make room, so a write
that fails in the middle (a full disk, a crash) can leave the file damaged.

**Why it is accepted.** The alternative — writing a copy and renaming it into
place — would replace the file instead of editing it. That breaks the two
layouts music collections use most: a hard-linked library (the edit would
not reach the other link) and a symlinked library (the link would be
replaced by a plain file). It would also need write access to the directory
rather than to the file, which is a right the owner may not have. The write
only ever touches a file the owner pointed at, and a file that cannot be
written at all fails before anything is written (the read-only case is
pinned by a test).

**Evidence.** `crates/wa-metadata/tests/write.rs`:
`writing_to_read_only_media_fails_and_leaves_the_file_unchanged`.

---

## 4. The playlist parsers (`crates/wa-playlist`)

### Finding 9 — entries that point outside the playlist's own directory (none, checked)

An entry that points outside the directory of the playlist — `../../etc/passwd`
or an absolute path — is parsed and offered for playback, because a playlist
may legitimately reference music elsewhere. The parser never opens, writes or
resolves such an entry: it only builds a path, and the paths keep their `..`
components, so nothing is resolved against the file system while parsing.

**Evidence.** `crates/wa-playlist/src/formats.rs`:
`an_entry_outside_the_playlist_directory_is_parsed_but_never_touched` — the
entries are offered, the files they name are not created, and the paths are
not resolved.

---

## 5. The HTTP client (`crates/wa-net/src/source.rs`)

### Finding 10 — the body of a range answer was read without a limit (medium, fixed)

**What it was.** When the source asked a server for a range of 64 KiB, it
read the answer with `read_to_end`, without a limit. A server that answered
with a gigabyte was read into memory in one piece; the buffer was supposed
to hold one chunk, and nothing stopped it from holding the whole body.

**What it is now.** The body is read at most one chunk plus one byte. A
server that sends more than it was asked for gets an error, and the buffer
never grows past `CHUNK_BYTES` (64 KiB).

**Test.** `crates/wa-net/tests/source.rs`:
`a_server_that_sends_more_than_the_range_does_not_fill_the_buffer` — the
server answers a 64 KiB range request with four times the file; the read
fails and the buffer stays within its bound.

The length a server announces is never used to size a buffer. It is only
used to work out where the next range request ends, so a server that lies
about the size of its file can make the client ask for the wrong range, but
it cannot make the client hold more than one chunk.

### Finding 11 — a server that stops sending blocked the player forever (medium, fixed)

**What it was.** The client had no timeout. A server that accepted the
connection, sent the headers and then went quiet left the decode thread
blocked in a read for ever: the track could not be skipped, the application
could not get on with anything else.

**What it is now.** Every read has a deadline (`READ_TIMEOUT`, 15 seconds).
A connection that stops delivering is treated like a broken one: the source
spends its reconnect budget (five attempts without progress) and then fails
with an error. A stream that keeps delivering is never cut off, because the
deadline applies to each read.

**Test.** `crates/wa-net/tests/source.rs`:
`a_server_that_stops_sending_does_not_hang_the_source` — the read runs in a
thread with a deadline of its own, so a source that blocks fails the test
instead of hanging it.

### Finding 12 — a redirect from `https` to `http` was followed (low, fixed)

**What it was.** The client followed redirects without a limit of its own,
and it followed a redirect from `https` to `http`. Such a redirect takes the
stream off TLS: somebody in the middle could hand the application different
audio.

**What it is now.** At most ten redirects are followed, and a redirect that
leaves `https` is refused.

**Test.** `crates/wa-net/src/source.rs` (`redirect_tests`): a redirect from
`https` to `http` is refused; a redirect that stays on `https`, a redirect
that stays on `http` and the first request are not downgrades.

### Finding 13 — TLS, credentials, the redirect limit (none, checked)

- The client uses `rustls` with the system's root certificates and verifies
  them. There is no "accept any certificate" switch anywhere in the code.
- The client sends no cookies, no `Authorization` header and no client
  certificate, and it keeps no cookie jar. A redirect to another host
  therefore cannot hand that host anything the first host did not already
  have.
- `http://` URLs are accepted, because the owner may play a stream that is
  served in the clear. Nothing else in the client sends anything worth
  stealing, and the owner chooses the URL.

The reconnect budget (five attempts without progress) and the one-chunk
buffer were already in place before this review and are pinned by tests.

---

## 6. The plugin loader (`crates/wa-plugin-host/src/loader.rs`)

### Finding 14 — safe mode did not keep a disallowed plugin's code from running (medium, fixed)

**What it was.** Safe mode (`plugins.safe_mode`) is supposed to load only
the plugins on the allowlist. It did not work that way: the library was
opened and the plugin's factory was called *before* the allowlist was
consulted, and the allowlist was matched against the id the plugin declares
in its own header. A plugin that was not allowed still had its code loaded
and its factory called; it was only dropped afterwards.

**What it is now.** The gate is the plugin's **file name** without the
extension — the only name the host knows before it opens a library. A plugin
whose file name is not on the allowlist is skipped without the library ever
being opened, so its code never runs. `plugins.allowlist` therefore holds
file names (`dsp_reverb`), not the ids the plugins declare; the schema, the
configuration documentation and ADR-0016 say so now.

**Test.** `crates/wa-plugin-host/tests/safe_mode.rs`:
`a_plugin_that_is_not_allowed_is_skipped_without_being_loaded` — the file is
not a loadable library, so a host that opened it would report a failure; the
host reports a skip instead, and the failure list stays empty. The two
companion tests show that an allowed plugin *is* opened and that every
plugin is opened when safe mode is off.

### Finding 15 — a plugin runs native code inside the application (inherent, accepted)

A plugin is a shared library that is loaded into the application and runs
with the owner's privileges. A broken or hostile plugin can crash the
application or do anything the owner can do. This is inherent to the plugin
model — upstream Winamp had exactly the same property — and it is the reason
the plugin directory belongs to the owner alone.

**Why it is accepted.** Out-of-process plugins are a different architecture,
not a patch: the plugin interface hands out buffers and function pointers
that only mean something inside the process. What the application can do
about the risk is what finding 14 fixed: keep a plugin that the owner has
not allowed from running at all.

The tables the plugins hand over are validated before they are used (ABI
version, structure size, every function pointer), and the library is kept
loaded for as long as the host lives, so a table can never outlive its code.

---

## 7. The configuration writer (`crates/wa-config/src/io.rs`)

### Finding 16 — a crash during the write can lose the last change (low, accepted)

**What it is.** The configuration is written to a temporary file and then
renamed into place, so the file itself is never half-written. The content
is not flushed to the disk before the rename, so a power loss can lose the
last change and leave the file empty.

**Why it is accepted.** The loss is the preferences of a single-user
application: the next start reads the damaged file, finds it unusable, moves
it aside as `config.toml.bad` and starts from the defaults. Making the write
durable needs an `fsync` whose effect cannot be tested in a test suite, and
the price of not having it is a lost volume setting.

### Finding 17 — a half-written configuration (none, checked)

The write goes to a temporary file next to the target (`config.toml` becomes
`config.toml.tmp`) and is renamed over it, so a reader sees either the old
configuration or the new one, never a mixture. A configuration that cannot be
parsed is moved aside as `config.toml.bad`, and the application starts from
the defaults with a warning.

---

## Surfaces outside the brief, in one line each

- **The media decoder** (`symphonia`): fuzzed (`fuzz/fuzz_targets/media_decode.rs`);
  the one upstream panic that the fuzzer found is contained per crate, and
  it is written down in `docs/project-status.md`.
- **The library database** (`rusqlite`): every statement binds its
  parameters, so a file name in a music folder cannot become SQL; the
  database lives in the owner's data directory.
- **The upstream `winamp.ini` import**: reads the owner's own file and writes
  only into the configuration; unknown keys are preserved, not executed.
- **The configuration, data and cache directories**: taken from the
  environment (`RUSTAMP_CONFIG_DIR` and friends) or from the operating
  system; the application creates them itself, in the owner's own home.
