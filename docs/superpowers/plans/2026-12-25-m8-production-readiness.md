# M8 — Production readiness Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the rewrite into an installable, named, trustworthy `rustamp`: a macOS `.app` plus portable Windows and Linux artifacts, a proven real-time callback path, fuzzed parsers, a reviewed attack surface, and documentation that matches the behaviour.

**Architecture:** The application keeps its current crate layout; only the user-visible name changes (`winamp-rs` → `rustamp`, binary, CLI, directories, log prefix). Packaging is a build script that assembles a macOS bundle, a Windows zip and a Linux tarball from the same release binary, driven by a tag-triggered CI workflow on the owner's private remote. Assurance is added as tests rather than as new machinery: the cpal callback body is extracted so the shipped code can be asserted allocation-free, bytes-level entry points are added so the untrusted parsers can be fuzzed, and the robustness gaps of M7 are pinned by tests.

**Tech Stack:** Rust 1.89 / edition 2024, clap 4, cpal 0.18, symphonia 0.6, lofty 0.26, `png` 0.18, cargo-fuzz + libFuzzer, criterion (via `cargo-criterion` in CI), GitHub Actions, macOS `iconutil`/`hdiutil`/`codesign`.

**Spec:** `docs/superpowers/specs/2026-12-25-m8-production-readiness-design.md` — the plan argues from the spec, so the spec travels with it; executors read both.

## Global Constraints

- The application is named `rustamp` in every user-visible string: the binary, the CLI program name, the bundle executable, the log prefix (`rustamp:`), the log environment variable (`RUSTAMP_LOG`), the window title, and the directory overrides (`RUSTAMP_CONFIG_DIR`, `RUSTAMP_DATA_DIR`, `RUSTAMP_CACHE_DIR`).
- The internal crate names stay `wa-*`; `config import-winamp` and `winamp.ini` keep their names because they name the upstream file the command reads.
- `#![forbid(unsafe_code)]` everywhere except the `wa-ui` host module and `wa-plugin-host`.
- Audio path invariants: the real-time callback only pulls from the ring — no allocation, lock, logging or blocking there; the WSOLA, the resampler and the crossfade mixer run on the decode thread, where allocation is allowed.
- Clean-room: no upstream code, assets, logos or trademarks in anything shipped; the upstream tree `../winamp` is never modified.
- New dependencies need a note in `docs/development/conventions.md` and must pass `cargo deny check`.
- The gate before any task is called done: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` all green.
- Commits go through the eval `commit` namespace only (`commit.draft({ repo: "../winamp-rs" })`, `d.take(...)`, `d.commit(...)`) — never `git add` or `git commit -a`.

## Review Focus

The spec implies these input classes; no task's tests exercise them until the listed task pins them.

1. **A skin archive that tries to escape or to expand** — a `../` entry name, an entry count or size past the caps. Expected: the entry is dropped or the archive is rejected; nothing is written outside the data directory. *(Already asserted in `crates/wa-skin/tests/archive.rs`; Task 9 adds the `skin_archive` fuzz target over the same code.)*
2. **A playlist whose entries point outside its own directory** (`../../etc/passwd`, an absolute path). Expected: the entry is parsed and offered for playback, but the parser never opens, writes or resolves anything outside the playlist's base directory. *(Task 11 — the playlist fuzz target and a path assertion.)*
3. **An HTTP stream that never ends, redirects to another host, or answers with a body larger than the file.** Expected: the reconnect budget holds at five attempts, the buffer does not grow without bound, and the position stays correct across a reconnect. *(Task 11 — the streaming soak test.)*
4. **A tag write to read-only or full media.** Expected: the command fails with a clear error and leaves the original file byte-for-byte unchanged. *(Task 11 — the read-only tag-write test.)*
5. **A device that dies in the middle of a crossfade.** Expected: the recovery resynchronises the incoming track at its own position, the crossfade state survives, and the track is not played twice. *(Task 11 — the crossfade/device-loss test.)*
6. **The first run after the rename, when the legacy data directory exists and the new one does not.** Expected: the legacy directory is moved once, the data is intact, and a second run does nothing. *(Task 2 — the migration tests.)*

---

### Task 1: Rename the application to `rustamp`

**Files:**
- Modify: `crates/wa-app/Cargo.toml` (the `[[bin]]` name)
- Modify: `crates/wa-app/src/cli.rs` (the clap program name, the `WINAMP_RS_LOG` mention, the argv[0] in the tests)
- Modify: `crates/wa-app/src/logging.rs` (the log environment variable)
- Modify: `crates/wa-app/src/commands.rs` (the version/doctor output prefix)
- Modify: `crates/wa-config/src/paths.rs` (the environment constants, the `ProjectDirs` triple)
- Modify: `crates/wa-ui/locales/en.toml`, `crates/wa-ui/locales/de.toml` (`window_title_main`)
- Modify: `crates/wa-ui/src/host.rs` (the `winamp-rs:` log prefixes)

**Interfaces:**
- Consumes: nothing.
- Produces: `wa_config::ENV_CONFIG_DIR == "RUSTAMP_CONFIG_DIR"`, `ENV_DATA_DIR == "RUSTAMP_DATA_DIR"`, `ENV_CACHE_DIR == "RUSTAMP_CACHE_DIR"`; the binary `rustamp`; the CLI program name `rustamp`.

- [ ] **Step 1: Write the failing tests**

In `crates/wa-app/src/cli.rs` tests, assert the program name and use `rustamp` as argv[0]:

```rust
#[test]
fn the_program_is_called_rustamp() {
    use clap::CommandFactory;
    assert_eq!(Cli::command().get_name(), "rustamp");
}
```

In `crates/wa-config/src/paths.rs` tests:

```rust
#[test]
fn the_environment_overrides_are_renamed() {
    assert_eq!(ENV_CONFIG_DIR, "RUSTAMP_CONFIG_DIR");
    assert_eq!(ENV_DATA_DIR, "RUSTAMP_DATA_DIR");
    assert_eq!(ENV_CACHE_DIR, "RUSTAMP_CACHE_DIR");
}

#[test]
fn the_platform_directories_belong_to_rustamp() {
    let env: HashMap<&str, &str> = HashMap::new();
    let paths = Paths::discover_with(|key| env.get(key).map(OsString::from)).expect("paths");
    assert!(paths.config_dir().to_string_lossy().contains("rustamp"));
    assert!(paths.data_dir().to_string_lossy().contains("rustamp"));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-config -p wa-app`
Expected: FAIL — the names still say `winamp-rs`.

- [ ] **Step 3: Apply the rename**

Set the `[[bin]]` name to `rustamp` in `crates/wa-app/Cargo.toml`; the clap `#[command(name = "rustamp", …)]`; the three environment constants; `ProjectDirs::from("dev", "rustamp", "rustamp")`; the log variable `RUSTAMP_LOG`; the log prefixes `rustamp:`; the `window_title_main` entries in both locale tables; and the argv[0] of every CLI test. Update the CLI's `--log-level` help text, which names the environment variable.

Two names stay as they are, because they describe the upstream format rather than the application: the `--about` text ("Rust reimplementation of the Winamp desktop player") and the `config import-winamp` command, which reads a `winamp.ini`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p wa-config -p wa-app -p wa-ui`
Expected: PASS.

- [ ] **Step 5: Check the built binary**

Run: `cargo run -q -p wa-app -- --version`
Expected: `rustamp 0.1.0`.

- [ ] **Step 6: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-app/Cargo.toml", "crates/wa-app/src/cli.rs", "crates/wa-app/src/logging.rs",
             "crates/wa-app/src/commands.rs", "crates/wa-config/src/paths.rs",
             "crates/wa-ui/locales/en.toml", "crates/wa-ui/locales/de.toml", "crates/wa-ui/src/host.rs");
await d.commit("Rename the application to rustamp", {
  body: ["Binary, CLI program name, log prefix, RUSTAMP_LOG, the directory overrides and the window title say rustamp; the crate names stay wa-*."],
});
```

---

### Task 2: Migrate the legacy data directories

**Files:**
- Modify: `crates/wa-config/src/paths.rs`

**Interfaces:**
- Consumes: `wa_config::Paths` (Task 1 renamed the triple).
- Produces: `wa_config::legacy_paths() -> Option<Paths>`, `wa_config::migrate_legacy_dirs(current: &Paths, legacy: &Paths) -> Result<Migration, PathsError>`, `wa_config::Migration { pub moved: Vec<PathBuf> }`; `Paths::discover()` performs the migration, `Paths::discover_with()` does not (it stays hermetic for tests).

- [ ] **Step 1: Write the failing tests**

In `crates/wa-config/src/paths.rs` tests:

```rust
#[test]
fn the_legacy_directory_is_moved_when_the_new_one_is_absent() {
    let root = tempfile::tempdir().expect("temp dir");
    let legacy = Paths::from_dirs(root.path().join("old/cfg"), root.path().join("old/data"), root.path().join("old/cache"));
    std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
    std::fs::write(legacy.config_dir().join("config.toml"), "x = 1").expect("write");

    let current = Paths::from_dirs(root.path().join("new/cfg"), root.path().join("new/data"), root.path().join("new/cache"));
    let migration = migrate_legacy_dirs(&current, &legacy).expect("migration");

    assert_eq!(migration.moved.len(), 1);
    assert_eq!(std::fs::read_to_string(current.config_dir().join("config.toml")).expect("read"), "x = 1");
    assert!(!legacy.config_dir().exists());
}

#[test]
fn an_existing_new_directory_leaves_the_legacy_data_alone() {
    let root = tempfile::tempdir().expect("temp dir");
    let legacy = Paths::from_dirs(root.path().join("old/cfg"), root.path().join("old/data"), root.path().join("old/cache"));
    let current = Paths::from_dirs(root.path().join("new/cfg"), root.path().join("new/data"), root.path().join("new/cache"));
    std::fs::create_dir_all(legacy.config_dir()).expect("legacy config");
    std::fs::create_dir_all(current.config_dir()).expect("new config");

    let migration = migrate_legacy_dirs(&current, &legacy).expect("migration");

    assert!(migration.moved.is_empty());
    assert!(legacy.config_dir().exists());
}
```

Also a test that a missing legacy directory yields an empty migration and no error.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-config`
Expected: FAIL — `migrate_legacy_dirs` does not exist.

- [ ] **Step 3: Implement the migration**

`legacy_paths()` builds `ProjectDirs::from("dev", "winamp-rs", "winamp-rs")` and returns its three directories, or `None` when the platform gives nothing. `migrate_legacy_dirs(current, legacy)` walks the three pairs (config, data, cache); for each, when the current directory does not exist and the legacy one does, it moves the legacy directory to the current path — `std::fs::rename` first, and a recursive copy plus a remove when the rename fails (a cross-device move) — and records the destination in `Migration::moved`. A failure returns `PathsError` and leaves the legacy directory untouched. `Paths::discover()` calls `discover_with` and then, when `legacy_paths()` yields something, calls `migrate_legacy_dirs`, logging what moved through `tracing::info!`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p wa-config`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-config/src/paths.rs");
await d.commit("wa-config: move the legacy data directories to the rustamp ones", {
  body: ["The legacy winamp-rs config, data and cache directories are moved once, when the rustamp directories do not exist yet."],
});
```

---

### Task 3: `rustamp` with no subcommand starts the desktop interface

**Files:**
- Modify: `crates/wa-app/src/cli.rs`
- Modify: `crates/wa-app/src/main.rs`

**Interfaces:**
- Consumes: the `Command` enum (`crates/wa-app/src/cli.rs`).
- Produces: `Cli::command: Option<Command>` — `None` means "start the desktop interface"; the `Ui` command keeps its options.

- [ ] **Step 1: Write the failing test**

In `crates/wa-app/src/cli.rs` tests, replace the "no arguments is a usage error" assertion with:

```rust
#[test]
fn no_subcommand_parses() {
    let cli = Cli::try_parse_from(["rustamp"]).expect("parse");
    assert!(cli.command.is_none());
}
```

and keep a test that an unknown subcommand still fails.

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-app cli::`
Expected: FAIL — `Cli::command` is not an `Option`.

- [ ] **Step 3: Implement the change**

Make the subcommand optional (`#[command(subcommand)] pub command: Option<Command>`) and dispatch `None` in `main.rs` to the same path as `Commands::Ui` with default options. The `--help` text gains a line saying that running `rustamp` without a command opens the desktop window.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p wa-app`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-app/src/cli.rs", "crates/wa-app/src/main.rs");
await d.commit("rustamp without a subcommand opens the desktop window", {
  body: ["Launch Services starts the bundle with no arguments, so the bare command now runs the UI."],
});
```

---

### Task 4: The application icon

**Files:**
- Create: `crates/wa-icon/Cargo.toml`
- Create: `crates/wa-icon/src/main.rs`
- Create: `crates/wa-icon/tests/icon.rs`
- Modify: `Cargo.toml` (the workspace member list)

**Interfaces:**
- Consumes: nothing.
- Produces: the binary `wa-icon <output-dir>` writes an `icon.iconset` directory (the PNG names `icon_16x16.png`, `icon_16x16@2x.png`, `icon_32x32.png`, `icon_32x32@2x.png`, `icon_128x128.png`, `icon_128x128@2x.png`, `icon_256x256.png`, `icon_256x256@2x.png`, `icon_512x512.png`, `icon_512x512@2x.png`) and `rustamp.ico` into the given directory.

- [ ] **Step 1: Write the failing test**

In `crates/wa-icon/tests/icon.rs`:

```rust
#[test]
fn the_icon_set_has_every_size_macos_expects() {
    let dir = tempfile::tempdir().expect("temp dir");
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_wa-icon"))
        .arg(dir.path())
        .status()
        .expect("run wa-icon");
    assert!(status.success());

    for name in ["icon_16x16.png", "icon_32x32@2x.png", "icon_512x512@2x.png"] {
        assert!(dir.path().join("icon.iconset").join(name).exists(), "{name} is missing");
    }
    assert!(dir.path().join("rustamp.ico").exists());
}

#[test]
fn the_largest_png_has_the_expected_size() {
    let dir = tempfile::tempdir().expect("temp dir");
    let _ = std::process::Command::new(env!("CARGO_BIN_EXE_wa-icon")).arg(dir.path()).status().expect("run wa-icon");
    let bytes = std::fs::read(dir.path().join("icon.iconset/icon_512x512@2x.png")).expect("read");
    let image = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = image.read_info().expect("png info");
    assert_eq!((reader.width(), reader.height()), (1024, 1024));
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-icon`
Expected: FAIL — the crate does not exist.

- [ ] **Step 3: Implement the tool**

Add `crates/wa-icon` to the workspace members. The crate depends on `png` (workspace) and nothing else: it draws the mark into an RGBA buffer by hand — a rounded square in a dark neutral tone with three vertical level bars of different heights in a warm accent — and encodes it with `png`. The same buffer is written at each required size; the `.ico` is assembled by hand as an ICO header plus the PNG payloads (Vista-style PNG-in-ICO). The drawing is the builder's to choose within the constraint: no Winamp logo, no upstream artwork, no text.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p wa-icon`
Expected: PASS.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-icon", "Cargo.toml");
await d.commit("Add the rustamp icon tool", {
  body: ["Draws the mark by hand and writes the macOS iconset plus a Windows ico; no upstream artwork."],
});
```

---

### Task 5: The macOS bundle and the portable artifacts

**Files:**
- Create: `scripts/package.sh`
- Create: `packaging/README.md`
- Create: `packaging/NOTICE.md`
- Modify: `.gitignore` (the `dist/` output directory)

**Interfaces:**
- Consumes: the `rustamp` binary (Task 1), the `wa-icon` tool (Task 4), the workspace version.
- Produces: `scripts/package.sh [--out-dir DIR]` writes `dist/rustamp-<version>-macos-arm64.dmg`, `dist/rustamp-<version>-windows-x86_64.zip` and `dist/rustamp-<version>-linux-x86_64.tar.gz` for the platform it runs on, and `dist/Rustamp.app` on macOS.

- [ ] **Step 1: Write the failing test**

There is no unit test for a shell script; the check is the script's own output. Add the script's contract to `scripts/package.sh` as a `--help` that prints the three artifact names, and verify it by hand:

Run: `bash scripts/package.sh --help`
Expected: the three artifact names and the usage.

- [ ] **Step 2: Write the packaging templates**

`packaging/README.md` states what the artifact is, how to run it, and the runtime dependency (ALSA on Linux, nothing on macOS and Windows). `packaging/NOTICE.md` states that the build is private and unlicensed, that it contains no upstream code, assets or trademarks, and that the third-party dependencies are listed by `cargo deny`.

- [ ] **Step 3: Implement the script**

`scripts/package.sh` builds the release binary with `cargo build --release --locked`, runs `wa-icon` into a temporary directory, and then:

- On macOS: assembles `Rustamp.app` (`Contents/MacOS/rustamp`, `Contents/Info.plist` with `CFBundleName` `Rustamp`, `CFBundleIdentifier` `dev.rustamp.rustamp`, `CFBundleExecutable` `rustamp`, `CFBundleIconFile` `AppIcon`, `LSMinimumSystemVersion` `13.0`, `NSHighResolutionCapable` `true`; `Contents/Resources/AppIcon.icns` built with `iconutil`; `Contents/PkgInfo` holding `APPL????`), signs it ad hoc with `codesign --sign -`, builds the DMG with `hdiutil` containing the app and an `/Applications` symlink, and copies `packaging/README.md` and `packaging/NOTICE.md` next to it.
- On Windows: writes the zip with `rustamp.exe` and the two documents.
- On Linux: writes the tarball with the binary and the two documents.

- [ ] **Step 4: Verify the macOS artifact**

Run: `bash scripts/package.sh` and then `ls dist/`, `codesign --verify --deep --strict dist/Rustamp.app`, and `open dist/Rustamp.app`.
Expected: the app is signed, and the window opens.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("scripts/package.sh", "packaging/README.md", "packaging/NOTICE.md", ".gitignore");
await d.commit("Package rustamp as a macOS bundle and portable artifacts", {
  body: ["Rustamp.app with a generated icon and an ad-hoc signature, a Windows zip and a Linux tarball."],
});
```

---

### Task 6: The CI gate, the benchmark job, the fuzz job, the release workflow

**Files:**
- Modify: `.github/workflows/ci.yml`
- Create: `.github/workflows/release.yml`
- Create: `scripts/ci-local.sh`

**Interfaces:**
- Consumes: the workflows in `.github/workflows/ci.yml`, the `v*` tag convention.
- Produces: a `check` job on three operating systems, blocking `msrv` and `deny` jobs, a `bench` job, a `fuzz` job, and a `release` workflow that attaches the three artifacts to the GitHub release.

- [ ] **Step 1: Tighten the existing workflow**

In `.github/workflows/ci.yml`: add `--locked` to every `cargo` invocation; remove `continue-on-error` from the `msrv` and `deny` jobs; keep the Linux `libasound2-dev` step.

- [ ] **Step 2: Add the benchmark job**

A `bench` job on `ubuntu-latest` that installs `cargo-criterion` through `taiki-e/install-action@cargo-criterion`, runs `cargo bench --workspace -- --save-baseline ci`, and lets the action compare against the stored baseline with a 10 % threshold. The job starts as `continue-on-error: true` — the benchmarks do not exist until Task 10 — and Task 10 flips it to blocking.

- [ ] **Step 3: Add the fuzz job**

A `fuzz` job on `ubuntu-latest` that installs `cargo-fuzz` through `taiki-e/install-action@cargo-fuzz`, then runs `cargo fuzz run <target> -- -runs=60000` for each target in `fuzz/fuzz_targets/`, on the seed corpora checked in. The job starts as `continue-on-error: true` — the targets do not exist until Task 9 — and Task 9 flips it to blocking.

- [ ] **Step 4: Add the release workflow**

`.github/workflows/release.yml` triggers on a `v*` tag: it checks out, installs the toolchain, builds the release binary, runs `scripts/package.sh` on macOS, Windows and Linux runners, and uploads the three artifacts to the GitHub release.

- [ ] **Step 5: Add the local equivalent**

`scripts/ci-local.sh` runs the same steps on the current machine: format check, clippy, check, test, `cargo deny check` when the tool is present.

- [ ] **Step 6: Verify the workflows locally**

Run: `bash scripts/ci-local.sh`
Expected: everything green.

- [ ] **Step 7: Get the remote**

Ask the owner to create the private repository and push `main`. This is the owner's step; the agent cannot create the account. Once the push exists, the `check` matrix runs on all three operating systems; watch it and fix what it finds (a Linux-only ALSA or a Windows-only path bug is exactly what this milestone is for).

- [ ] **Step 8: Settle the MSRV**

When the `msrv` job first runs it may fail: the dependency set has never been built on 1.89. If it fails, raise the declared `rust-version` in `Cargo.toml` to the version that does build, update the MSRV job to that version, and record the change in `docs/project-status.md`. Do not open a dependency-downgrade project.

- [ ] **Step 9: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take(".github/workflows/ci.yml", ".github/workflows/release.yml", "scripts/ci-local.sh");
await d.commit("Make CI the gate and add the bench, fuzz and release jobs", {
  body: ["The MSRV and cargo-deny jobs block; the tag workflow publishes the three artifacts."],
});
```

---

### Task 7: The allocation proof over the real-time callback path

**Files:**
- Modify: `crates/wa-output-cpal/src/lib.rs`
- Modify: `crates/wa-output-cpal/Cargo.toml` (the `assert_no_alloc` dev-dependency)
- Create: `crates/wa-output-cpal/tests/no_alloc.rs`
- Modify: `crates/wa-audio/tests/no_alloc.rs`

**Interfaces:**
- Consumes: `wa_audio::AudioSource` (the ring puller).
- Produces: `wa_output_cpal::fill_output(source: &mut dyn AudioSource, samples: &mut [f32])` — the body the cpal callback runs on the audio thread, extracted so the test drives the shipped code.

- [ ] **Step 1: Write the failing test**

In `crates/wa-output-cpal/tests/no_alloc.rs`:

```rust
#![allow(missing_docs)]

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use wa_audio::{AudioSource, audio_ring};

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

struct RingPuller {
    consumer: <the consumer type `audio_ring` returns>,
    channels: u16,
}

impl AudioSource for RingPuller {
    fn fill(&mut self, out: &mut [f32]) -> usize {
        let popped = self.consumer.pop(out);
        out[popped..].fill(0.0);
        popped / usize::from(self.channels)
    }
}

#[test]
fn the_callback_body_does_not_allocate() {
    let (mut producer, consumer) = audio_ring(16_384 * 2);
    let mut source = RingPuller { consumer, channels: 2 };
    let mut buffer = vec![0.0_f32; 1_024 * 2];
    producer.push(&buffer);

    assert_no_alloc(|| {
        for _ in 0..64 {
            wa_output_cpal::fill_output(&mut source, &mut buffer);
        }
    });
}
```

Copy the ring types from the existing proof in `crates/wa-audio/tests/no_alloc.rs`, which already
builds the same puller; the allocator names are the ones that file uses.

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p wa-output-cpal --test no_alloc`
Expected: FAIL — `fill_output` does not exist.

- [ ] **Step 3: Extract the callback body**

In `crates/wa-output-cpal/src/lib.rs`, add `pub fn fill_output(source: &mut dyn AudioSource, samples: &mut [f32])` that fills `samples` from `source` and call it from the cpal callback closure in place of the inline `source.fill(samples)`.

- [ ] **Step 4: Add the chain test**

In `crates/wa-audio/tests/no_alloc.rs`, add a test that runs a session at speed 1.25 (the WSOLA active) with a crossfade in progress, and asserts that the *callback body* allocates nothing while the chain feeds it. The decode-thread work stays outside the asserted region.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p wa-output-cpal -p wa-audio`
Expected: PASS.

- [ ] **Step 6: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-output-cpal/src/lib.rs", "crates/wa-output-cpal/tests/no_alloc.rs", "crates/wa-audio/tests/no_alloc.rs");
await d.commit("Prove the real-time callback path allocates nothing", {
  body: ["The cpal callback body is extracted and asserted allocation-free while the WSOLA and the crossfade mixer run."],
});
```

---

### Task 8: Bytes-level entry points for the parsers

**Files:**
- Modify: `crates/wa-metadata/src/lib.rs`
- Modify: `crates/wa-playlist/src/lib.rs`, `crates/wa-playlist/src/formats.rs`
- Modify: `crates/wa-codec/src/lib.rs`, `crates/wa-codec/src/source.rs` (new, if needed)

**Interfaces:**
- Consumes: `lofty::probe::Probe`, the playlist parsers, `symphonia`'s `MediaSource`.
- Produces:
  - `wa_metadata::read_bytes(bytes: &[u8]) -> Result<FileMetadata, MetadataError>`
  - `wa_playlist::Format` (`M3u`, `Pls`, `Xspf`, `B4s`, `Wpl`, `Asx`), `Format::from_extension(ext: &str) -> Option<Format>`, `wa_playlist::parse_bytes(bytes: &[u8], format: Format) -> Result<Playlist, PlaylistError>`
  - `wa_codec::open_bytes(bytes: &[u8]) -> Result<Box<dyn Decoder>, CodecError>`

- [ ] **Step 1: Write the failing tests**

In `crates/wa-metadata/src/lib.rs` tests: `read_bytes` on the bytes of a tagged fixture returns the same title as `read` on the file, and on random bytes returns a `MetadataError` rather than panicking.

In `crates/wa-playlist/src/lib.rs` tests: `parse_bytes(b"#EXTM3U\ntrack.mp3\n", Format::M3u)` yields one entry; `parse_bytes` on invalid UTF-8 returns `PlaylistError::Malformed`; `Format::from_extension("pls")` is `Some(Format::Pls)` and `from_extension("txt")` is `None`.

In `crates/wa-codec/src/lib.rs` tests: `open_bytes` on the bytes of a WAV fixture decodes and reports the sample rate; on random bytes it returns a `CodecError`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-metadata -p wa-playlist -p wa-codec`
Expected: FAIL — the three functions do not exist.

- [ ] **Step 3: Implement the metadata entry point**

`read_bytes` probes a `BufReader<Cursor<&[u8]>>` with lofty and maps the result onto the same `FileMetadata` the file path produces. `read(path)` keeps its behaviour and may be expressed in terms of `read_bytes`.

- [ ] **Step 4: Implement the playlist entry point**

Add the public `Format` enum, `Format::from_extension`, and `parse_bytes`, which decodes UTF-8, strips a byte-order mark and dispatches to the existing private parsers with an empty base directory and an origin of `<bytes>`. Rewrite `load` to read the file and call `parse_bytes` with the format its extension selects, keeping the relative-path resolution against the playlist's own directory.

- [ ] **Step 5: Implement the codec entry point**

`open_bytes` wraps the bytes in a `Read + Seek` source that reports a known length — the same `MediaSource` contract `wa-net` implements — and opens it through the existing symphonia opener. If symphonia does not implement its `MediaSource` for `Cursor<Vec<u8>>`, add a small `BytesSource` in `crates/wa-codec/src/source.rs` with `is_seekable` true and `byte_len` set.

- [ ] **Step 6: Run the tests to verify they pass**

Run: `cargo test -p wa-metadata -p wa-playlist -p wa-codec`
Expected: PASS.

- [ ] **Step 7: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-metadata/src/lib.rs", "crates/wa-playlist/src/lib.rs",
             "crates/wa-playlist/src/formats.rs", "crates/wa-codec/src/lib.rs", "crates/wa-codec/src/source.rs");
await d.commit("Add bytes-level entry points for the metadata, playlist and codec parsers", {
  body: ["The fuzz targets need parsers that take bytes rather than a path."],
});
```

---

### Task 9: Fuzz targets for the untrusted parsers

**Files:**
- Create: `fuzz/Cargo.toml`
- Create: `fuzz/fuzz_targets/skin_archive.rs`, `skin_sprites.rs`, `skin_modern.rs`, `metadata.rs`, `playlist.rs`, `media_decode.rs`
- Create: `scripts/gen-fuzz-seeds.sh`
- Modify: `Cargo.toml` (exclude the `fuzz` directory from the workspace)

**Interfaces:**
- Consumes: `wa_skin::Archive::open`, `wa_skin::Bitmap::decode_bmp`, `wa_skin::assemble_modern`, `wa_metadata::read_bytes`, `wa_playlist::parse_bytes` with `Format`, `wa_codec::open_bytes` (Task 8).
- Produces: six cargo-fuzz targets, each with a seed corpus under `fuzz/corpus/<target>/`.

- [ ] **Step 1: Set up the fuzz crate**

`fuzz/Cargo.toml` declares the crate, the `libfuzzer-sys` dependency and the workspace crates as path dependencies, and lists `[[bin]]` entries for the six targets. Add `exclude = ["fuzz"]` to the workspace root so the stable toolchain never builds it.

- [ ] **Step 2: Write the targets**

Each target is a `fuzz_target!` that takes the arbitrary bytes and drives one parser, ignoring the error:

- `skin_archive`: `wa_skin::Archive::open(data)`.
- `skin_sprites`: open the archive and run `Bitmap::decode_bmp` over every entry.
- `skin_modern`: open the archive and call `assemble_modern`.
- `metadata`: `wa_metadata::read_bytes(data)`.
- `playlist`: pick the `Format` from the first byte and call `parse_bytes`.
- `media_decode`: `wa_codec::open_bytes(data)`, then read a few frames.

- [ ] **Step 3: Generate the seed corpora**

`scripts/gen-fuzz-seeds.sh` copies the committed fixtures and the malformed inputs from `fixtures/audio/malformed/` into the six corpus directories, and the skin fixtures into the skin corpora.

- [ ] **Step 4: Run the fuzzers briefly**

Run: `cargo +nightly fuzz run skin_archive -- -runs=20000`
Expected: no crash. Repeat for each target.

Then remove `continue-on-error: true` from the `fuzz` job in `.github/workflows/ci.yml`.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("fuzz", "scripts/gen-fuzz-seeds.sh", "Cargo.toml");
await d.commit("Fuzz the skin, metadata, playlist and media parsers", {
  body: ["Six cargo-fuzz targets with seed corpora built from the committed fixtures."],
});
```

---

### Task 10: Benchmarks and the regression gate

**Files:**
- Create: `crates/wa-codec/benches/decode.rs`
- Create: `crates/wa-audio/benches/resample.rs`
- Create: `crates/wa-audio/benches/callback.rs`
- Modify: `Cargo.toml` (the criterion dev-dependency), `crates/wa-codec/Cargo.toml`, `crates/wa-audio/Cargo.toml`

**Interfaces:**
- Consumes: the decoder, the resampler stage, the ring.
- Produces: the criterion benchmarks `decode/<format>`, `resample/44100_to_48000`, `callback/ring_pop`, each with `criterion_group!` and `criterion_main!`.

- [ ] **Step 1: Write the benchmarks**

`crates/wa-codec/benches/decode.rs` decodes a committed fixture (FLAC and MP3) and measures the decode throughput; `crates/wa-audio/benches/resample.rs` measures the resampler at 44 100 → 48 000; `crates/wa-audio/benches/callback.rs` measures the ring pop the callback performs.

- [ ] **Step 2: Run them**

Run: `cargo bench --workspace`
Expected: the three groups run and print their measurements.

Then remove `continue-on-error: true` from the `bench` job in `.github/workflows/ci.yml`, so the regression gate is real from now on.

- [ ] **Step 3: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-codec/benches", "crates/wa-audio/benches", "Cargo.toml",
             "crates/wa-codec/Cargo.toml", "crates/wa-audio/Cargo.toml");
await d.commit("Add decode, resample and callback benchmarks", {
  body: ["Criterion benchmarks for the three paths the milestone measures."],
});
```

---

### Task 11: The robustness pass

**Files:**
- Modify: `crates/wa-net/tests/source.rs`
- Modify: `crates/wa-audio/tests/engine.rs`
- Modify: `crates/wa-metadata/tests/write.rs`
- Modify: `crates/wa-playlist/src/formats.rs` (or its tests) for the path assertion

**Interfaces:**
- Consumes: the local HTTP server harness in `crates/wa-net/tests/source.rs`, the flaky sink harness in `crates/wa-audio/tests/engine.rs`, `wa_metadata::write_tags`.
- Produces: four tests, one per failure mode.

- [ ] **Step 1: The streaming test**

A test that serves a long body from the local server, drops the connection in the middle, and asserts that the source reconnects within the backoff budget, that the read position stays consistent with what was delivered, and that the internal buffer does not grow past a bound.

- [ ] **Step 2: The crossfade and device-loss test**

In `crates/wa-audio/tests/engine.rs`: start a crossfade, make the sink fail while the fade runs, and assert that the recovery resynchronises the incoming track at its own position, that the fade state survives, and that the incoming track is not played twice.

- [ ] **Step 3: The read-only media test**

In `crates/wa-metadata/tests/write.rs`: make the target file read-only, call `write_tags`, assert that the call fails with `MetadataError::Io`, and assert that the file's bytes are unchanged.

- [ ] **Step 4: The playlist path test**

Assert that a playlist entry naming `../../etc/passwd` is parsed as an entry (the parser does not touch the filesystem) and that nothing outside the playlist's base directory is opened or created.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p wa-net -p wa-audio -p wa-metadata -p wa-playlist`
Expected: PASS. If a test fails, the production code is at fault — fix the cause, never the assertion.

- [ ] **Step 6: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-net/tests/source.rs", "crates/wa-audio/tests/engine.rs",
             "crates/wa-metadata/tests/write.rs", "crates/wa-playlist");
await d.commit("Pin the M7 robustness gaps with tests", {
  body: ["A dropped stream, a device that dies during a crossfade, a read-only tag write and a playlist that points outside its directory."],
});
```

---

### Task 12: The reachable accessibility subset

**Files:**
- Modify: `crates/wa-ui/src/model.rs` (the focus state)
- Modify: `crates/wa-ui/src/app.rs` (the focus actions)
- Modify: `crates/wa-ui/src/host.rs` (the Tab and Enter handling, the Reduce Motion query)
- Modify: `crates/wa-ui/src/windows/main.rs` (the focus rectangle)
- Modify: `crates/wa-ui/Cargo.toml` (the macOS-only dependency)
- Modify: `crates/wa-ui/locales/en.toml`, `crates/wa-ui/locales/de.toml` (the new strings)

**Interfaces:**
- Consumes: `UiAction`, `UiModel`, the main window layout.
- Produces: `wa_ui::FocusTarget` (the focusable widgets of the main window, in the classic layout order), `UiModel::focus: Option<FocusTarget>`, `UiAction::FocusNext`, `UiAction::FocusPrevious`, `UiAction::ActivateFocus`, `wa_ui::reduced_motion() -> bool`.

- [ ] **Step 1: Write the failing tests**

In `crates/wa-ui/tests/app.rs`: `FocusNext` moves the focus to the next widget and wraps around; `FocusPrevious` moves back; `ActivateFocus` on the play button issues a play action; with `reduced_motion` on, the title scroll does not advance and the visualiser bands stay still.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p wa-ui`
Expected: FAIL — the focus state and the actions do not exist.

- [ ] **Step 3: Implement the focus model**

Add `FocusTarget` to `crates/wa-ui/src/model.rs` with the main window's focusable widgets in the classic layout order (the transport buttons, the position bar, the volume and balance sliders, the shuffle and repeat toggles, the equalizer and playlist toggles, the window buttons). `UiModel` gains `focus: Option<FocusTarget>`. `UiApp` handles `FocusNext`, `FocusPrevious` and `ActivateFocus`: the first two move the focus and wrap, the third maps the focused widget onto the same action the mouse click produces.

- [ ] **Step 4: Wire the keys**

In `crates/wa-ui/src/host.rs`: `Tab` sends `FocusNext`, `Shift+Tab` sends `FocusPrevious`, `Enter` sends `ActivateFocus`. The existing transport bindings stay as they are.

- [ ] **Step 5: Draw the focus rectangle**

In `crates/wa-ui/src/windows/main.rs`: when the model has a focus, draw a one-pixel rectangle around the focused widget's rectangle in the skin's focus colour.

- [ ] **Step 6: Honour Reduce Motion**

Add `wa_ui::reduced_motion() -> bool`. On macOS it reads the system setting through `objc2-app-kit` (a macOS-only dependency, added to `crates/wa-ui/Cargo.toml` behind `[target.'cfg(target_os = "macos")'.dependencies]`); elsewhere it returns `false`. When it is on, the title marquee does not scroll and the visualiser bands stop moving.

- [ ] **Step 7: Run the tests to verify they pass**

Run: `cargo test -p wa-ui`
Expected: PASS.

- [ ] **Step 8: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("crates/wa-ui");
await d.commit("wa-ui: a focus ring over the main window and Reduce Motion support", {
  body: ["Tab and Shift-Tab cycle the focus, Enter activates it, the canvas draws the focus rectangle, and the macOS Reduce Motion setting freezes the marquee and the visualiser."],
});
```

---

### Task 13: The security review

**Files:**
- Create: `docs/security/m8-review.md`
- Modify: whatever the findings touch (the fix for each finding)

**Interfaces:**
- Consumes: the surfaces listed in the spec.
- Produces: the review document, with each finding either fixed (with a test) or recorded as an accepted risk.

- [ ] **Step 1: Review the surfaces**

Go through them one by one, reading the code and writing the finding as it emerges:

- The skin archive parser (`crates/wa-skin/src/archive.rs`): the entry, size and total caps; the path-traversal rule; that nothing is ever written to disk.
- The modern skin XML parser and the playlist XML parsers: entity handling, recursion depth, unbounded allocation.
- The metadata reader (lofty) and the tag writer: the read path on hostile files, and whether a write can leave a truncated file.
- The playlist parsers: the path handling (the Review Focus item 2).
- The HTTP client (`crates/wa-net/src/source.rs`): the redirect behaviour, TLS, whether the response body is bounded, whether a `Content-Length` lie can grow the buffer.
- The plugin loader (`crates/wa-plugin-host/src/loader.rs`): it loads native code from a directory the owner controls — the risk is the owner's own plugins, and the review says so and confirms the safe-mode switch exists.
- The config writer: whether a crash mid-write loses the configuration.

- [ ] **Step 2: Write the review**

`docs/security/m8-review.md` lists each surface, the finding, the severity, and either the fix or the accepted risk with its reason. No finding stays without one of the two.

- [ ] **Step 3: Fix what the review found**

For each finding that is ours to fix: add a failing test, fix the code, and watch the test pass. A finding that is accepted is written down instead, with the reason.

- [ ] **Step 4: Run the gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: green.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("**");
await d.commit("Review the reachable attack surfaces and fix what the review found", {
  body: ["docs/security/m8-review.md records every finding as fixed or accepted."],
});
```

---

### Task 14: The documentation

**Files:**
- Create: `docs/manual/cli.md`
- Create: `docs/manual/install.md`
- Modify: `README.md`, `docs/project-status.md`, `docs/compatibility/feature-matrix.md`, `docs/architecture/migration-roadmap.md`, `docs/development/conventions.md`

**Interfaces:**
- Consumes: the built binary and the packaging script.
- Produces: the manual, the install guide, and the status updates.

- [ ] **Step 1: Write the CLI manual**

`docs/manual/cli.md` documents every command and flag, in the order `rustamp --help` lists them, with a worked example for each. Verify each line against the built binary as it is written: `rustamp <command> --help` and one real invocation per command.

- [ ] **Step 2: Write the install guide**

`docs/manual/install.md` covers building from source, installing the macOS app (build, drag to `/Applications`, the Gatekeeper note for a downloaded build), running the Windows zip and the Linux tarball, and where the configuration and the library live on each platform.

- [ ] **Step 3: Update the status documents**

`docs/project-status.md` gains the M8 row with the verified test count and the manual checks recorded. `docs/compatibility/feature-matrix.md` marks what M8 delivered. `docs/architecture/migration-roadmap.md` marks M8 complete with its acceptance criteria ticked. `README.md` names the application `rustamp` and points at the manual. `docs/development/conventions.md` records the new dependencies (the macOS accessibility binding, and criterion and libfuzzer-sys as dev-only).

- [ ] **Step 4: Verify the manual against the binary**

Run each command in the manual and compare the output with what the manual claims.
Expected: no discrepancy.

- [ ] **Step 5: Commit**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("docs", "README.md");
await d.commit("Document the rustamp command line and the installation", {
  body: ["Every command verified against the built binary; the status documents carry the M8 row."],
});
```

---

### Task 15: The final gate, the review and the merge

**Files:**
- Modify: `docs/project-status.md` (the final test count)

**Interfaces:**
- Consumes: everything above.
- Produces: a merged `main` with a green gate.

- [ ] **Step 1: Run the full gate**

Run: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: green, with the final test count recorded in `docs/project-status.md`.

- [ ] **Step 2: Build the artifacts one more time**

Run: `bash scripts/package.sh` and open the macOS app, run the Windows zip and the Linux tarball on their platforms (or through CI).
Expected: all three launch.

- [ ] **Step 3: Review the branch**

Dispatch a fresh reviewer over the whole branch against the spec, with the same rigour as the M7 review: the findings must be fixed or answered before the merge.

- [ ] **Step 4: Merge**

Merge the branch into `main` with `--no-ff`, re-run the gate on `main`, and delete the branch.

- [ ] **Step 5: Commit the status update**

```js
const d = await commit.draft({ repo: "../winamp-rs" });
await d.take("docs/project-status.md");
await d.commit("M8: production readiness", {
  body: ["The milestone is merged: the artifacts ship, the gate is green, and the review findings are addressed."],
});
```
