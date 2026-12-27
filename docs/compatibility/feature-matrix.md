# Feature Compatibility Matrix

Feature-by-feature mapping from the existing Winamp desktop source to the Rust rewrite. Source evidence paths are relative to the upstream repository (`community` @ `0954e03b`). Milestones are defined in [migration-roadmap.md](../architecture/migration-roadmap.md).

**Status legend** — Source: `Exists` (implemented and built), `Partial`, `Absent`, `Non-goal` (deliberately out of scope). Rust: `Planned` (milestone), `Done` (verified in this repo), `Deferred`, `Rejected`.

## Implementation status (updated 2026-12-27, end of Milestone 8)

M8 delivered: the `rustamp` rename, no-subcommand desktop launch, macOS
`.app` + Windows zip + Linux tarball packaging (`scripts/package.sh`),
an allocation-free real-time callback proof, fuzzed untrusted parsers,
criterion benchmarks, a robustness pass, an accessibility subset and a
security review ([`docs/security/m8-review.md`](../security/m8-review.md)).
The release CI workflow exists but has not run on a remote yet.

| Area | Verified now | Remaining |
|---|---|---|
| Core playback | play / pause / stop, sample-accurate seek, position clock, volume, pan, buffer and underrun handling, resampling, channel mixing, device selection plumbing, replay gain, verified gapless trimming, crossfade, playback speed, device-failure recovery, multichannel layouts | — |
| Codecs | MP3, WAV, FLAC, Ogg Vorbis, AAC (MP4), ALAC (MP4), AIFF, MKV audio, ADPCM — exact frame counts, accurate seeks | Opus and WavPack deferred (ADR-0017) |
| Output | cpal sink (enumeration, selection by id, latency reporting), null sink for tests, device-failure recovery with backoff and default-device fallback | — |
| Playlist | model and operations, M3U / M3U8 / PLS / XSPF import and export, B4S / WPL / ASX import, portable relative-path writing, directory scan | library-backed persistence (not planned, ADR-0009) |
| Player | transport state machine, playlist integration, play queue, repeat off / one / all, shuffle, events, status snapshot, crossfade, playback speed | — |
| Metadata | tags for ID3v1/v2, APEv2, Vorbis comments, MP4 `ilst`, RIFF INFO; embedded artwork; audio properties; tag writing | — |
| Media library | SQLite schema v2 with migrations, incremental indexing, FTS5 search with `LIKE` fallback, artwork storage | library-backed playlists (not planned), NDE import (impossible) |
| Settings | TOML configuration with unknown-key preservation, `winamp.ini` importer that keeps unmapped keys | — |
| Skins, plugins, UI, streaming | classic skins, plugin host, desktop UI, HTTP streaming (`wa-net`), localisation | — |

## 1. Core playback

| Feature | Source | Evidence | Rust equivalent | Milestone | Verification |
|---|---|---|---|---|---|
| Play / pause / stop | Exists | `Src/Winamp/Play.cpp`, `In_Module::Play/Pause/Stop` | `wa-player` transport state machine; engine pause = stop feeding + keep stream | M2 | integration test: state transitions + frame accounting |
| Seek (ms) | Exists | `In_Module::SetOutputTime`, `Out_Module::Flush(t)` | decoder seek → resampler flush → ring-buffer flush → position base reset | M2 | test: seek lands within ±1 frame of target on fixtures |
| Track position | Exists | `Out_Module::GetOutputTime/GetWrittenTime` | frames-written clock + device latency compensation (`cpal::OutputCallbackInfo`) | M2 | test: position monotonic, matches decoded frames |
| Volume (0–255) | Exists | `Out_Module::SetVolume` | engine-side f32 gain (sample-accurate, backend-independent) | M2 | test: gain applied to rendered output |
| Pan (−128..128) | Exists | `Out_Module::SetPan` | engine-side constant-power pan | M2 | test: L/R energy ratio |
| Gapless playback | Partial | `in_mp3` (`LAMEinfo.cpp`, `config_gapless`, `endCut`); `out_ds` `HINT_EOF_GAPLESS`; fades disable gapless | engine keeps output stream open across track boundaries; exact frame counts from decoder | M2 (basic) / M7 (verified MP3 trimming) ✅ | test: MP3 decode length equals the WAV reference after trimming |
| Crossfade | Partial | `out_ds` only (`wa2.cpp`, `ds_ipc.h`) | two-source mixer in `wa-audio` with configurable fade window | M7 ✅ | test: overlapping region energy envelope |
| Sample-rate conversion | Exists (OS) | `Resampler.h` (Windows ACM) | `rubato` in `wa-audio`, engine-owned | M2 | test: resampled length/ratio, no NaN, DC preserved |
| Channel management (mono/stereo/5.1) | Partial | output plugin negotiation | engine downmix/upmix to device layout | M2 (stereo/mono) / M7 (multichannel) ✅ | test: channel count + energy conservation |
| Playback speed / pitch | **Absent** | no tempo/pitch DSP in tree | WSOLA time-stretch in `wa-dsp`, driven by the session | M7 ✅ | test: duration ratio, no clicks (spectral flux) |
| Buffer management / underruns | Exists | `Out_Module::CanWrite/Write` backpressure | SPSC ring buffer, prebuffer target, underrun counter + event | M2 | test: underrun path emits silence + event, no panic |
| Device selection | Exists | output plugin preferences | `cpal` device enumeration, stable `DeviceId`, persisted selection | M2 | test: enumerate + select by id (null-safe in CI) |
| Device-failure recovery | Partial | output plugins handle device loss individually | engine reopens stream with backoff, resyncs to position, falls back to default device | M7 ✅ | test: simulated stream error → recovery |
| ReplayGain | Partial | `Src/ReplayGainAnalysis`, `ml_rg`, `IN_MODULE_FLAG_REPLAYGAIN*` | `wa-dsp` loudness scan + engine gain stage | M6 ✅ | test: gain applied from tags/scan |

## 2. Audio formats (codec matrix)

Symphonia 0.6.1 capability set was verified against its published support matrix while writing this document; every "symphonia" row below is backed by that matrix, and every "FFI" row is a known gap.

| Format | Source plugin | Source status | Rust decoder | Plan | Milestone |
|---|---|---|---|---|---|
| MP3 (MPEG-1/2/2.5 Layer I–III) | `in_mp3` (mpg123/IPP, LAME/Xing/VBRI) | Exists | symphonia `mpa` | Pure Rust | M2 |
| WAV / PCM (incl. ADPCM) | `in_wave` | Exists | symphonia `wav` + `pcm`/`adpcm` | Pure Rust | M2 |
| FLAC | `in_flac` | Exists | symphonia `flac` | Pure Rust | M2 |
| Ogg Vorbis | `in_vorbis` | Exists | symphonia `ogg` + `vorbis` | Pure Rust | M2 |
| AAC-LC (MP4/M4A, ADTS) | `in_mp4`, `Src/aacdec`, `aacdec-mft` | Exists | symphonia `isomp4` + `aac` | Pure Rust | M2 |
| ALAC | `in_mp4`, `Src/alac` | Exists | symphonia `isomp4` + `alac` | Pure Rust | M2 |
| AIFF | — (not in source) | Absent | symphonia `aiff` | Bonus | M7 ✅ |
| MKV/WebM audio | `in_mkv` | Exists | symphonia `mkv` | Audio-only | M7 ✅ |
| Opus | — (not in source) | Absent | **not in symphonia 0.6.1** | Deferred — no pure-Rust decoder, FFI rejected (ADR-0017) | Deferred (ADR-0017) |
| WavPack | `in_wv` | Exists | no mature pure-Rust decoder | Deferred — no pure-Rust decoder, FFI rejected (ADR-0017) | Deferred (ADR-0017) |
| Tracker modules (MOD/S3M/XM/IT) | `in_mod-openmpt` (libopenmpt) | Exists | no pure-Rust equivalent | FFI (`libopenmpt`) | M8 (stretch) |
| MIDI | `in_midi` (DirectMusic) | Exists | none portable | Non-goal (documented) | — |
| CD audio (CDDA) | `in_cdda` | Exists | none | Non-goal (no optical media target) | — |
| WMA / DRM | `in_wmvdrm` | Exists | none | Non-goal (DRM) | — |
| Video (AVI/FLV/NSV/SWF/DirectShow, VPx/H.264/Theora) | `in_avi`, `in_flv`, `in_nsv`, `in_swf`, `in_dshow`, `Src/vp*`, `Src/h264*`, `Src/theora` | Exists | — | **Non-goal** (audio-focused rewrite) | — |
| DSD (DSF/DFF) | — | Absent | tags only (lofty) | Non-goal | — |

## 3. DSP, EQ, analysis

| Feature | Source | Evidence | Rust equivalent | Milestone |
|---|---|---|---|---|
| DSP plugin chain | Exists | `DSP.H` (`ModifySamples`, ½×–2× sample growth), `DSP.cpp` | `wa-dsp` `DspStage` trait; host-owned buffers; bounded output | M6 |
| 10-band EQ + preamp | Exists | `Eq.cpp`, `eq10dsp.h`, `EQSet(on, data[10], preamp)` (0–64, 31 = 0 dB) | biquad bank reproducing band centres/Q from `eq10dsp.h`; identical slider mapping | M4 |
| Spectrum / waveform taps | Exists | `SABuffer.h` (512-sample FFT window), `SA.cpp`, `VIS.H` (`[2][576]` buffers) | `wa-dsp` analysis tap + `realfft`; same 576-sample contract for vis plugins | M4 |
| Replay gain | Exists | `IN2.H` (`IN_MODULE_FLAG_REPLAYGAIN`), `ReplayGain.cpp`, `REPLAYGAIN_*` tags | `wa-dsp` loudness scan (K-weighting, absolute/relative gating) + `wa-metadata` tag reading; `wa-player` applies per-track gain, peak-capped, with a scan cache | M6 |
| VU meters | Exists | `vu.cpp` | peak/RMS meters in analysis tap | M4 |
| Built-in visualization | Exists | `classic_vis.cpp`, `vis_nsfs`, `vis_avs`, `vis_milk2` | classic spectrum/oscilloscope in `wa-ui`; AVS/MilkDrop out of scope (EEL VM) | M4 / Non-goal |
| Time-stretch | Absent | — | WSOLA in `wa-dsp` | M7 ✅ |

## 4. Playlist and media library

| Feature | Source | Evidence | Rust equivalent | Milestone |
|---|---|---|---|---|
| Playlist model (filename, title, length, extended info) | Exists | `Src/playlist/Playlist.h`, `pl_entry.h` | `wa-playlist` entries + stable ids; source metadata kept (incl. hash/cloud fields) for import fidelity | M2 |
| Add / remove / insert / move / clear | Exists | `Playlist.h` | `wa-playlist` ops with undo journal | M2 |
| Sort (title/filename/directory), reverse, randomize | Exists | `Playlist.h`, `api_playlistmanager.h` | same ops + stable sort + seeded shuffle | M2 |
| M3U / M3U8 read+write | Exists | `M3ULoader`, `M3UWriter`, `M3U8Writer` | `wa-playlist` importers/exporters (UTF-8 + BOM handling) | M2 |
| PLS read+write | Exists | `PLSLoader`, `PLSWriter` | `wa-playlist` | M2 |
| XSPF | Exists | `Src/xspf` | `wa-playlist` | M3 |
| B4S / WPL / WPZ / ASX | Exists | `Src/playlist/B4S*`, `Src/Winamp/{wpl,wpz,b4s,asx,ASXv2}.cpp` | import (read) first; export for B4S only if needed | M3 (import) |
| Directory loading / recursion | Exists | `api_playlistmanager::LoadDirectory`, `WinampDirectoryLoad` | `wa-playlist` scan with extension filter | M2 |
| Multiple playlists + persistence | Exists | `api_playlists.h`, `PlaylistsXML.cpp` | `wa-playlist` + `wa-library` storage | M3 |
| Play queue | Exists | `Src/Winamp/PlayQueue.cpp`, `Src/Agave/Queue` | `wa-player` queue | M3 |
| Media library DB | Exists | `Src/nde`, `ml_local`, `api_mldb.h` | SQLite (`rusqlite`) with documented schema; **NDE files are not imported** (format not reverse-engineered) | M3 |
| Library plugins (history, devices, autotag, transcode, …) | Exists (20) | `Src/Plugins/Library/ml_*` | history + playlists + replay-gain first; others deferred | M3 / M7 |
| Search / filter | Exists | `Src/nde/Query.h`, `Filter.h`, `ml_local` filters | SQL + FTS5 | M3 |
| Album art | Exists | `Src/albumart`, `ml_local/AlbumArtCache.cpp`, `Agave/AlbumArt` | `wa-metadata` embedded art + folder art + cached blobs | M3 |

## 5. Metadata

| Feature | Source | Evidence | Rust equivalent | Milestone |
|---|---|---|---|---|
| ID3v1 / ID3v2 | Exists | `Src/id3v2`, `in_mp3/ID3v1.cpp`, `ID3v2.cpp` | `lofty` | M3 |
| APEv1 / APEv2 | Exists | `Src/apev2` | `lofty` | M3 |
| Vorbis comments (FLAC/OGG) | Exists | `in_flac`, `in_vorbis` | `lofty` | M3 |
| MP4 `ilst` | Exists | `in_mp4` | `lofty` | M3 |
| RIFF INFO / AIFF text | Exists | `in_wave` | `lofty` | M3 |
| Lyrics3 | Exists | `in_mp3/Lyrics3.cpp` | `lofty` (MP3) | M3 |
| Artwork extraction | Exists | `Src/albumart`, `AlbumArtRetrieval.cpp` | `lofty::picture` | M3 |
| Tag query language (`tagz`) | Exists | `Src/tagz`, `api_tagz.h` | deferred; SQL/FTS covers library queries | Deferred |
| Writing tags | Partial | plugin-dependent | `wa-metadata::write_tags` — read-modify-write patch; artwork and `REPLAYGAIN_*` preserved | M7 ✅ |

## 6. Skins and UI

| Feature | Source | Evidence | Rust equivalent | Milestone |
|---|---|---|---|---|
| Classic skin loading (`.wsz`/`.zip`/`.wal`) | Exists | `Src/Winamp/Skins.cpp` (minizip), `pledit.txt`, `viscolor.txt` | `wa-skin` archive reader + sprite atlas + region/alpha masks (done, M5) | M5 ✅ |
| Classic main window / EQ / playlist editor layout | Exists | `draw_main.cpp`, `draw_eq.cpp`, `draw_pe.cpp`, sprite names in `draw.cpp`/`Winamp.rc` | pixel-exact layout model + renderer, built-in skin (done, M4); real skin assets in M5 (done) | M4 (built-in) / M5 (skins) ✅ |
| Bitmap fonts (text/numbers sprites) | Exists | `text.bmp`, `numbers.bmp`, `nums_ex.bmp`, `gen.bmp` | embedded `font8x8` bitmap font (done, M4); skin fonts in M5 (done) | M4 (built-in) / M5 (skins) ✅ |
| Modern WasabiXML skins | Exists | `Src/Wasabi/api/skin` (`SkinParser`), bundled `skin.xml` + `xml/*.xml` | XML element model subset (done, M5: backdrop model, scripts ignored); **full fidelity blocked by Maki** | M5 (subset) ✅ / M8 (stretch) |
| Maki scripts (`.m`/`.maki`) | Exists | `Src/resources/skins/*/scripts`, `Src/Wasabi/api/script` | **Non-goal** (custom VM + widget bindings); documented limitation | — |
| Window snapping / docking / shading | Exists | `Src/Wasabi/api/wndmgr/snappnt.cpp`, `skinWindow.cpp` | `wa-ui` window manager (done, M4) | M4 |
| Always-on-top, transparency, non-rectangular windows | Exists | `main_nonclient.cpp`, `dwm.cpp`, `alphamgr.cpp` | always-on-top (done, M4); per-pixel alpha and non-rectangular windows need the GPU backend (M5) | M4 (always-on-top) / M5 |
| Media library UI | Exists | `gen_ml`, `ml_*` | `wa-ui` library views | M6 |
| Embedded browser / minibrowser | Exists | `Src/omBrowser` (CEF), `mb*.cpp` | **Non-goal** | — |
| Localization | Exists | `Src/Agave/Language`, `Src/resources/languages` | `wa-ui` string table + locale files (`en`, `de`) | M7 ✅ |

## 7. Plugins and extensibility

| Feature | Source | Evidence | Rust equivalent | Milestone |
|---|---|---|---|---|
| Input plugins | Exists | `IN2.H`, `In.cpp` | `wa-plugin-api` input vtable (C ABI, versioned) | M6 |
| Output plugins | Exists | `OUT.H`, `Out.cpp` | output vtable | M6 |
| DSP plugins | Exists | `DSP.H`, `DSP.cpp` | DSP vtable (host-owned buffers, ½×–2× growth contract preserved) | M6 |
| Visualization plugins | Exists | `VIS.H`, `VIS.cpp` | vis vtable (`[2][576]` spectrum/waveform contract preserved) | M6 |
| General-purpose plugins | Exists | `GEN.H`, `gen.cpp` | general vtable + host services | M6 |
| Wasabi service registry | Exists | `Src/Wasabi/api/service` | replaced by explicit host API vtable (no FOURCC/GUID registry) | M6 |
| Classic Winamp plugin binary compatibility | Exists (Windows x86/x64) | `IN2.H`/`OUT.H`/`DSP.H`/`VIS.H`/`GEN.H` + `WM_WA_IPC` | **Windows-only legacy bridge** (32-bit host process, HWND + IPC emulation) — feasibility study first | M6 (study) / M8 (stretch) |
| `WM_WA_IPC` external API | Exists | `Src/Winamp/ipc.cpp`, `wa_ipc.h` | Windows compatibility shim for legacy external tools | M8 (stretch) |
| COM automation / JSAPI / DDE | Exists | `ApplicationCOM.cpp`, `JSAPI2_*.cpp`, `Dde.cpp` | **Non-goal** | — |
| Sandboxing / out-of-process plugins | Absent | plugins load in-process | optional out-of-process mode for input/output; DSP/vis stay in-process | M6 (design) |

## 8. Networking, streaming, online

| Feature | Source | Evidence | Rust equivalent | Milestone |
|---|---|---|---|---|
| HTTP streaming playback (Icecast/Shoutcast style) | Exists | `Src/replicant/jnetlib`, `Src/Winamp/Http.cpp` | `wa-net` (blocking reqwest + native-tls, not rustls) feeding `wa-codec` over a `MediaSource`; security review: [`docs/security/m8-review.md`](../security/m8-review.md) | M7 ✅ |
| Playlist URLs / remote playlists | Exists | `Src/Winamp/jnetcom.cpp`, `HTTPRetrieveFile.cpp` | `wa-net` + `wa-playlist` URL entries | Deferred (not delivered in M8) |
| UPnP discovery | Exists | `Src/replicant/ssdp` | deferred | Deferred (not delivered in M8) |
| Account login, online services, ads, feeds, update checks | Exists | `Src/auth`, `ml_online`, `ml_wire`, `ml_fanzone`, `ml_hotmixradio`, `ml_nft`, `AdData.cpp`, `updateService.cpp` | **Non-goal** (no service backend; privacy-positive default) | — |
| Gracenote CDDB / MusicID | Exists (prebuilt DLLs) | `Src/gracenote/*.dll` | **Non-goal** (proprietary, no source) | — |
| SHOUTcast server | Exists | `dsp_sc`, `sc_serv3` | **Non-goal** | — |

## 9. Configuration, persistence, platform integration

| Feature | Source | Evidence | Rust equivalent | Milestone |
|---|---|---|---|---|
| INI configuration (`winamp.ini`, `paths.ini`) | Exists | `Config.cpp`, `PathsINI.cpp`, `registry.cpp` | TOML config + **importer for `winamp.ini`** | M1 (config) / M3 (importer) |
| Playlist/library persistence | Exists | `Src/playlist`, `Src/nde` | files + SQLite | M2–M3 |
| Windows file associations | Exists | `Src/Elevator` (`IFileTypeRegistrar`), `options_filetypes.cpp` | per-platform registration behind `wa-platform` | M8 |
| Tray icon, media keys | Exists | `SYSTRAY.cpp`, `gen_tray`, `gen_hotkeys` | `wa-platform` traits (Windows SMTC, Linux MPRIS, macOS Now Playing) | M4–M8 |
| DPI awareness | Exists | `dpi.cpp` | integer-scaled skin rendering | M4 |
| Safe mode / compatibility mode | Exists | `main.cpp`, `Out.cpp` whitelist | plugin safe-mode (allowlist) — the allowlist names plugin *file names* (e.g. `dsp_reverb`), not the ids plugins declare; `plugins.output` and `plugins.settings` hold header ids | M6 |
| Installer / packaging | Exists | NSIS (`Src/installer`), `Src/Mastering` | `scripts/package.sh`: macOS `.app` + `.dmg` (ad-hoc signed, not notarised), Windows zip, Linux tarball; no MSI/NSIS, AppImage/Flatpak/Nix | M8 ✅ |
| Video playback | Exists | see §2 | **Non-goal** | — |
| CD burning | Exists | `Src/burnlib`, `BurnManager.cpp` | **Non-goal** | — |
| Portable device sync | Exists | `Src/Plugins/Portable/pmp_*` | **Non-goal** | — |

## 10. Coverage summary

| Area | Source features | Planned | Deferred | Non-goal |
|---|---|---|---|---|
| Core playback | 14 | 14 | 0 | 0 |
| Codecs | 16 | 8 | 3 | 5 |
| DSP/EQ/analysis | 6 | 5 | 1 | 0 |
| Playlist + library | 14 | 13 | 1 | 0 |
| Metadata | 9 | 8 | 1 | 0 |
| Skins/UI | 10 | 7 | 1 | 2 |
| Plugins | 10 | 7 | 2 | 1 |
| Networking/online | 6 | 2 | 1 | 3 |
| Config/platform | 10 | 7 | 0 | 3 |

Non-goals are deliberate: video, burning, portable sync, DRM, proprietary online services, browser embedding, COM/DDE automation, and the Maki scripting VM. Each is recorded here so scope is explicit rather than forgotten.
