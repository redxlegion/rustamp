# rustamp

`rustamp` is a clean-room desktop audio player: a Rust reimplementation of a
classic Winamp-style interface, built from scratch. This archive contains a
release build of the player together with this document and `NOTICE.md`.

## Running it

- **macOS:** mount the `.dmg` and drag `Rustamp.app` into `/Applications`
  (or open `Rustamp.app` directly). No installation step is needed.
- **Windows:** unzip the archive and run `rustamp.exe`.
- **Linux:** extract the tarball and run `./rustamp` from the extracted
  directory.

Run with no arguments to open the desktop interface.

## Runtime dependencies

- **macOS and Windows:** none beyond the operating system itself.
- **Linux:** ALSA (`libasound2` on Debian/Ubuntu) for audio output.
