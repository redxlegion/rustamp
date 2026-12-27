# Installing and running rustamp

`rustamp` ships as a release binary packaged per platform by
`scripts/package.sh`, which builds the release binary and assembles:

| Platform | Artifact | Contents |
|---|---|---|
| macOS | `rustamp-<version>-macos-<arch>.dmg` | `Rustamp.app` |
| Windows | `rustamp-<version>-windows-<arch>.zip` | `rustamp.exe` |
| Linux | `rustamp-<version>-linux-<arch>.tar.gz` | `rustamp` |

Each archive also carries the packaging `README.md` and `NOTICE.md`.
Build one for the platform you are on:

```bash
scripts/package.sh                 # writes dist/
scripts/package.sh --out-dir DIR   # writes into DIR instead
```

## macOS

Mount the `.dmg` and drag `Rustamp.app` into `/Applications`, or open
`Rustamp.app` directly. The bundle is ad-hoc signed (`codesign --sign -`)
and is **not notarised**, so a downloaded build may be stopped by
Gatekeeper on first launch; use the system’s “open anyway” flow for a
downloaded copy, or build from source (below) to avoid the prompt.

## Windows

Unzip the archive and run `rustamp.exe`. No installer is required and
there are no runtime dependencies beyond the operating system.

## Linux

Extract the tarball and run `./rustamp` from the extracted directory.
Audio output needs ALSA (`libasound2` on Debian/Ubuntu) for the cpal
backend.

## Building from source

```bash
cargo build --workspace --release
```

The resulting binary is `target/release/rustamp`. The MSRV declared in
the workspace manifest is Rust 1.89; the toolchain pinned in
`rust-toolchain.toml` is `stable`. (The 1.89 build of this dependency
set has not been verified locally — see the known unknowns in
`docs/project-status.md`.)

## Where configuration and data live

By default the platform directories are used, under the `rustamp` name.
On macOS they are:

| | macOS |
|---|---|
| Configuration | `~/Library/Application Support/dev.rustamp.rustamp/` |
| Data (library database, playlists, skins, plugins) | same directory as configuration on macOS |
| Cache | `~/Library/Caches/dev.rustamp.rustamp/` |

On Linux and Windows the `directories` crate resolves the equivalent
XDG / `%APPDATA%` / `%LOCALAPPDATA%` locations; `rustamp doctor` prints
the resolved configuration file, data directory and cache directory on
any platform.

The exact paths on your machine are printed by `rustamp config path`
(configuration file) and `rustamp doctor`. Override any of the three
directories with `RUSTAMP_CONFIG_DIR`, `RUSTAMP_DATA_DIR` or
`RUSTAMP_CACHE_DIR`. The configuration file itself is
`config.toml` in the configuration directory; `--config <PATH>` uses a
different file instead.

On first run after the rename from `winamp-rs`, any legacy
`winamp-rs` directories are moved once to the new `rustamp` locations;
if the new directory already exists, the legacy data is left untouched.
