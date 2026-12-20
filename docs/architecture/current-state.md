# Current State — Winamp Desktop Source (as-is)

| Field | Value |
|---|---|
| Upstream repository | <https://github.com/alexfreud/winamp> |
| Branch / commit | `community` @ `0954e03b3acbc11b6c90298598db6b6469568d72` ("Initial community commit") |
| Working tree at survey | clean; nothing in the upstream tree was modified |
| Survey date | 2026-12-20 (read-only) |
| License | Winamp Collaborative License 1.0 (`LICENSE.md`) — see [§13](#13-legal-constraints) |

Every claim below cites a path in the upstream tree. Paths are relative to the repository root.

## 1. What this repository is

The full Winamp 5.x desktop client source as released to the community: a Windows-only C++ application plus its plugin ecosystem, the Wasabi GUI/skin toolkit, the Agave service layer, a custom database engine, and ~1.5 GB of vendored third-party dependencies.

| Measure | Value |
|---|---|
| Solution entries (`winampAll_2019.sln`) | 191 (150 `.vcxproj` builds + 41 solution folders) |
| Source files outside `Src/external_dependencies` | 6,704 (3,507 `.h`, 2,485 `.cpp`, 344 `.c`, 193 `.idl`, 150 `.rc`, 25 `.hpp`) |
| Lines in those files | ≈1.56 M |
| Vendored dependencies | `Src/external_dependencies` — 1.5 GB |

The tree is not a "small classic player": it is a 25-year-old product with two UI generations, two plugin generations, video playback, CD burning, portable-device sync, an embedded browser, and online services.

## 2. Toolchain and build

- **Compiler/IDE:** Visual Studio 2019, x86 and x64 (`README.md`, `Src/winampAll/build_winampAll_2019.cmd`, `build_winamp_{x86,x64}_{Debug,Release}_2019.cmd`).
- **Pinned proprietary SDK:** Intel IPP **6.1.1.035** (must be exactly that build) — `README.md`.
- **Vendored/pinned libs:** OpenSSL **1.0.1u** (static, built by `Src/winampAll/build_vs_2019_openssl_{x86,64}.cmd`), DirectX 9 SDK (June 2010), libvpx 1.8.2 (ShiftMediaProject fork, `libvpx_v1.8.2_msvc16.7z`), mpg123 (`libmpg123.7z`), libopenmpt, libmp4v2, giflib, libdiscid, cpr (`Src/external_dependencies`).
- **vcpkg ports** (`vcpkg-ports/`): spdlog, zlib, pthread, restclient-cpp, openssl, mpg123, mp3lame, minizip, libvpx, libvorbis, libsndfile and others; version pins in `vcpkg-ports/LibraryVersions.json`.
- **Release engineering:** `Src/Mastering/` is *build/release automation* (`build_installer.cmd`, `build_mud.cmd`, `build_orb.cmd`, `build_wadetect.cmd`, `build_wbm.cmd`, `build_webdev.cmd`, beta channel XML), not audio mastering. Repo tooling: `automate-git.py`, `vcpkg_version_finder.py`, `install-packages.cmd`, `cef_x86.bat`.
- **Installer:** NSIS (`Src/installer`, e.g. `Src/installer/winamp/utils/skins.nsh`).
- **Partial non-Windows build scaffolding:** `Src/Wasabi/Wasabi.xcodeproj`, `Src/Wasabi/bfc/bfc.xcodeproj`, `Src/playlist/playlist.xcodeproj` exist; the application shell and all plugins are Windows-only.

## 3. Processes and entry points

| Binary | Source | Entry point |
|---|---|---|
| `winamp.exe` (main client, project `winampv6`) | `Src/Winamp` (386 files) | `WinMain` — `Src/Winamp/main.cpp:508` |
| `winampa.exe` (tray agent) | `Src/winampa` | `WinMain` — `Src/winampa/Main.cpp:563` |
| Plugins | `Src/Plugins/{Input,Output,DSP,Visualization,General,Library,Encoder,Portable}` | `DllMain` + one exported getter per category (see [§6](#6-plugin-architecture-two-generations)) |
| `Src/winampAll` | build scripts + vendored archives only — **not** a project | — |

### Startup sequence (observed in `WinMain`)

1. `InitCommonControlsEx`, `QueryPerformanceFrequency` (global `freq` used for timing).
2. App reference counter (`InitAppRefCounterObject`), `SetErrorMode`, DLL search hardening (`SetDllDirectoryW(L"")` then the `Shared` directory — supporting DLLs load from `Shared`).
3. `BuildAppName()` → `init_config()` → `LoadPathsIni()` → `ParseParameters(...)` → `setup_config()`.
4. Compatibility-mode guard (`read_compatmode()`, `allowcompat` INI key) with a blocking message box.
5. Window creation: `main_Create()` (`Src/Winamp/main_init.cpp:107`) and `InitInstance()` (`main_init.cpp:237`) register the window class and create the main window; the message loop and window procedure live in `main_wndproc.cpp`, `main_timer.cpp`, `main_mouse.cpp`, `main_buttons.cpp`, `main_display.cpp`, `main_nonclient.cpp`, `main_close.cpp`, `main_command.cpp`.

## 4. Layered architecture

```mermaid
flowchart TB
  subgraph app["Application shell — Src/Winamp (Windows, Win32/GDI)"]
    main["main*.cpp — window, message loop, startup"]
    ipc["ipc.cpp — WM_WA_IPC handler (1632 lines)"]
    cfg["Config.cpp / PathsINI.cpp — INI config"]
    draw["draw*.cpp — classic-skin GDI painting"]
    eng["In.cpp / Out.cpp / DSP.cpp / VIS.cpp / Eq.cpp / Resampler.cpp"]
  end
  subgraph wasabi["Wasabi toolkit — Src/Wasabi (portable C++)"]
    bfc["bfc — foundation classes, Dispatchable"]
    svc["api/service — service registry"]
    skin["api/skin — XML skin engine, widgets"]
    wnd["api/wnd + api/wndmgr — windows, layout, snapping"]
    script["api/script — script objects (Maki bindings)"]
  end
  subgraph agave["Agave services — Src/Agave"]
    ag["Config, Metadata, AlbumArt, DecodeFile, Encode, Language, Queue, Random, URIHandler, ExplorerFindFile, PlaylistColouriser, Component"]
  end
  subgraph data["Data / utility"]
    pl["Src/playlist — playlist manager + handlers"]
    nde["Src/nde — Nullsoft Database Engine"]
    nu["Src/nu, Src/pfc, Src/nsutil, Src/tataki, Src/replicant (nx, jnetlib, ssdp, metadata)"]
  end
  subgraph plugins["Plugins — Src/Plugins"]
    p["Input, Output, DSP, Visualization, General, Library, Encoder, Portable"]
  end
  main --> eng & ipc & cfg & draw
  eng --> wasabi
  app --> agave
  app --> pl
  pl --> nde
  app --> nu
  plugins <--> app
  plugins --> wasabi
```

`Src/Winamp/api.h` is the app's service wiring: service manager, syscall callbacks, memory manager, URL manager, palette/gamma managers, tagz, application, metadata, thread pool, stats, playlist manager, playlists manager, download manager, album art, skin API.

## 5. Audio architecture

The design is **decoder-driven push**: there is no central mixer in the application. Each input plugin owns a decode thread and pushes PCM into the selected output plugin; the application injects DSP, EQ and visualization callbacks into the input plugin.

```mermaid
flowchart LR
  file["File / stream"] --> inmod["Input plugin decode thread<br/>(e.g. in_mp3 DecodeThread.cpp)"]
  inmod -->|"dsp_dosamples(), EQSet()"| dsp["App DSP chain + EQ<br/>DSP.cpp, Eq.cpp, eq10dsp.h"]
  inmod -->|"SAAddPCMData / VSAAdd"| vis["Spectrum / waveform taps<br/>SA.cpp, SABuffer.h, classic_vis.cpp, vu.cpp"]
  inmod -->|"outMod->Write(buf, len<=8192)<br/>backpressure via CanWrite()"| outmod["Output plugin<br/>out_ds / out_wasapi / out_wave / out_disk"]
  outmod --> dev["Audio device"]
  app["App: In.cpp / Out.cpp<br/>playback state, plugin switching"] -.->|"Flush(t) on seek,<br/>SetVolume/SetPan, Pause"| outmod
```

### 5.1 Input plugin contract — `In_Module` (`Src/Winamp/IN2.H:58-153`)

- **Identity/handshake:** `version` (`IN_VER` 0x101, `IN_VER_OLD` 0x100, `IN_UNICODE` 0x0F000000, `IN_VER_RET` with `IN_INIT_RET` for init status), `description`, `hMainWindow`, `hDllInstance`, `FileExtensions` (double-NUL list), `is_seekable`, `UsesOutputPlug` (now a flags field: `IN_MODULE_FLAG_USES_OUTPUT_PLUGIN`, `_EQ`, `_REPLAYGAIN`, `_REPLAYGAIN_PREAMP`), `service` (`api_service*`, 5.66+).
- **Lifecycle:** `Init()` (returns `IN_INIT_SUCCESS`/`IN_INIT_FAILURE` at `IN_VER_RET`), `Quit()`, `Config(HWND)`, `About(HWND)`.
- **Metadata:** `GetFileInfo(file, title, length_in_ms)` (`GETFILEINFO_TITLE_LENGTH` 2048), `InfoBox(file, HWND)` → `INFOBOX_EDITED`/`INFOBOX_UNCHANGED`, `IsOurFile(fn)`.
- **Transport:** `Play(fn)` (0 ok / -1 not found / other = stop), `Pause`, `UnPause`, `IsPaused`, `Stop`, `GetLength`, `GetOutputTime`, `SetOutputTime(ms)` (seek; typically signals the decode thread, which calls `outMod->Flush(ms)`).
- **Volume:** `SetVolume(0..255)`, `SetPan(-127..127)`.
- **Host-injected callbacks:** `SAVSAInit/SAVSADeInit`, `SAAddPCMData`, `SAGetMode`, `SAAdd` (in-window vis), `VSAAddPCMData`, `VSAGetMode`, `VSAAdd`, `VSASetInfo(srate, nch)` (vis plugins), `dsp_isactive`, `dsp_dosamples(short* samples, numsamples, bps, nch, srate)` (may return up to 2× input samples), `EQSet(on, char data[10], preamp)` (0–64 per band, 31 = 0 dB, 0 = +12 dB, 63 = −12 dB), `SetInfo(bitrate, srate, stereo, synched)`, `outMod`.
- **Export:** `winampGetInModule2` (undecorated, `__cdecl`); optional `winampUninstallPlugin`.

### 5.2 Output plugin contract — `Out_Module` (`Src/Winamp/OUT.H:19-73`)

- **Handshake:** `version` (`OUT_VER` 0x10, `OUT_VER_U` 0x11), `description`, `id` (module id; documented ids: waveout 32, disk 33, dsound 38, xfade 63, gapless 64, NULL 65, mm2 69, wasapi 70), `hMainWindow`, `hDllInstance`.
- **Device:** `Open(samplerate, numchannels, bitspersamp, bufferlenms, prebufferms)` → max latency in ms; `bufferlenms == -666` means "use my clock for video sync" (out_ds disables silence-eating); `Close()`.
- **Data path:** `Write(char* buf, int len)` — non-blocking, `len <= 8192` always, returns 1 when it cannot accept data yet; `CanWrite()` — bytes currently writable, never decreases unless `Write`/`Close`; `IsPlaying()`.
- **Control:** `Pause(int)` → previous state, `SetVolume(0..255)`, `SetPan(-128..128)`, `Flush(int t)` (drop buffers, restart at time `t`, used for seeking), `GetOutputTime()`, `GetWrittenTime()` (vis sync).
- **Exports:** `winampGetOutModule`; optional `winampGetOutModeChange(int mode)` with `OUT_UNSET` / `OUT_SET` / `OUT_PLAYBACK`.

### 5.3 Output selection and loading — `Src/Winamp/Out.cpp`

Preload order `out_ds.dll`, `out_wave.dll`, `out_disk.dll`, then a directory scan of `OUT_*.DLL` in the plugin directory (max 31 modules); `winampGetOutModule` is resolved with `GetProcAddress`, version-checked, `Init()`-ed; safe mode admits only three whitelisted module ids. On teardown, modules are `Quit()`-ed and deliberately **not** `FreeLibrary`-ed ("might be subclassing" the main window).

### 5.4 Gapless, fades, resampling, DSP, visualization

- **Gapless MP3:** `in_mp3` parses Xing/LAME (`LAMEinfo.cpp`) and VBRI (`CVbriHeader.cpp`) headers and uses exact sample counts (`m_vbr_samples`) plus `endCut` under `config_gapless` (`Src/Plugins/Input/in_mp3/DecodeThread.cpp:361,674`, `ExtendedRead.cpp:212-283`). Seeking inside the encoder-delay region is an acknowledged TODO (`DecodeThread.cpp:81`).
- **Fades/crossfade:** implemented in the DirectSound output plugin, not the app: `Src/Plugins/Output/out_ds/wa2.cpp` (`HINT_EOF`, `HINT_EOF_GAPLESS`, `cfg_fade_stop`, `cfg_fade_firststart`, `cfg_buf_ms`) with an IPC surface in `ds_ipc.h` (`DS_IPC_SET_CROSSFADE`, `DS_IPC_SET_CROSSFADE_TIME`, …). Its own UI states fades disable gapless playback (`res_wa2/out_ds2.rc:124`). No crossfade/gapless code exists in `out_wasapi`, `out_wave`, or `out_disk`.
- **Resampling:** Windows ACM (`Src/Winamp/Resampler.h` uses `HACMSTREAM`), wrapped by `ResamplingReader` (`RESAMPLE_BUFFERSIZE 1024`) — Windows-only, quality/latency bounded by the OS codec.
- **DSP:** plugins expose `winampDSPHeader` (`Src/Winamp/DSP.H`; `DSP_HDRVER` 0x20/0x22, `winampDSPGetHeader2`, `ModifySamples` returns between ½× and 2× input samples); host side `Src/Winamp/DSP.cpp`. Bundled: `dsp_sps` ("Nullsoft Signal Processing Studio DSP"), `dsp_sc` (SHOUTcast server), `sc_serv3`, plus SDK sample `dsp_test`.
- **EQ:** 10-band, `Src/Winamp/Eq.cpp`, `eq10dsp.h`, `Equi.cpp`; contract via `EQSet`.
- **Visualization taps:** `SABuffer` (512-sample FFT window, `SABUFFER_WINDOW_INCREMENT 256`), `SA.cpp`, `classic_vis.cpp`, `vu.cpp`; vis plugins get `spectrumData[2][576]` / `waveformData[2][576]` (`Src/Winamp/VIS.H`). Bundled vis: `vis_avs` (AVS, EEL-scripted), `vis_milk2` (MilkDrop 2), `vis_nsfs` ("Nullsoft Tiny Fullscreen").
- **Decode-to-file / transcoding:** `Src/Winamp/DecodeFile.cpp`, `OutputPluginAudioStream.cpp` (output plugin wrapped as an Agave `ifc_audiostream`, `Src/Agave/DecodeFile/ifc_audiostream.h`), encoders `enc_lame`, `enc_flac`, `enc_vorbis`, `enc_wav`, `enc_wma`, `enc_fhgaac`.
- **Video:** DirectDraw/D3D9/GDI/overlay outputs (`vid_*.cpp`, `VideoOutput*.cpp`) and video input plugins — out of scope for this rewrite (see [feature matrix](../compatibility/feature-matrix.md)).

## 6. Plugin architecture (two generations)

### 6.1 Classic Winamp C ABI (2.x/5.x)

| Category | Header | Export | Version constants |
|---|---|---|---|
| Input | `Src/Winamp/IN2.H` | `winampGetInModule2` | `IN_VER_OLD` 0x100, `IN_VER` 0x101, `IN_VER_RET` |
| Output | `Src/Winamp/OUT.H` | `winampGetOutModule` | `OUT_VER` 0x10, `OUT_VER_U` 0x11 |
| DSP | `Src/Winamp/DSP.H` | `winampDSPGetHeader2` | `DSP_HDRVER` 0x20 / 0x22 (HWND variant) |
| Visualization | `Src/Winamp/VIS.H` | `winampVisGetHeader` | `VIS_HDRVER` 0x101 / 0x102 |
| General purpose | `Src/Winamp/GEN.H` | `winampGetGeneralPurposePlugin` | `GPPHDR_VER` 0x10, `GPPHDR_VER_U` 0x11 |

All categories use `__cdecl`, undecorated exports, `HWND`/`HINSTANCE` handles, and optional `winampUninstallPlugin` (`*_PLUGIN_UNINSTALL_NOW` / `_REBOOT`). Unicode variants arrived in 5.64+; init-status returns and the injected `api_service*` in 5.66+.

**Host IPC surface:** `WM_WA_IPC` (`WM_USER`) handled in `Src/Winamp/ipc.cpp` (1,632 lines) with the constant set in `Src/Winamp/wa_ipc.h` (2,400+ lines) and `FRONTEND.H`; `WM_COPYDATA` for file/URL payloads; `WM_COMMAND` IDs (`WINAMP_BUTTON1..5`, `WINAMP_VOLUMEUP`, `WINAMP_FILE_PLAY`, …). Loaders: `In.cpp`/`InW.cpp` (input), `Out.cpp` (output), `DSP.cpp`, `VIS.cpp`, `gen.cpp` (general).

### 6.2 Wasabi/Agave service architecture

- **Registry:** `api_service` (`Src/Wasabi/api/service/api_service.h`) — `service_register/deregister`, enumeration by **FOURCC** type, lookup by **GUID**, `service_lock`/`clientLock`/`release` refcounting, `service_compactDuplicates` for lazy factories.
- **Factories:** `waServiceFactory` (Dispatchable); lazy factories (`Src/Winamp/LazyServiceFactory.cpp`) defer loading.
- **Dispatch:** `Dispatchable` + `DISPATCH_CODES` integer dispatch (`_call(CODE, default, …)`) — a hand-rolled vtable that is *not* a stable C++ ABI (MSVC layout, `NOVTABLE`).
- **Lifecycle notifications:** `SvcNotify::ONREGISTERED`, `ONSTARTUP`, `ONAPPRUNNING`, `ONSHUTDOWN`, `ONDEREGISTERED`, `ONDBREADCOMPLETE`, `ONBEFORESHUTDOWN`.
- **Components:** `.w5s` DLLs exporting `GetWinamp5SystemComponent`, loaded by `Src/Winamp/W5S.cpp` (`w5s_load`, `w5s_init`, binary manifests via `Src/wbm`).
- **Agave service interfaces** (`Src/Agave/*`): Config, Metadata, AlbumArt, DecodeFile, Encode, Language, Queue, Random, URIHandler, ExplorerFindFile, PlaylistColouriser, Component.

### 6.3 Plugin categories present in the tree

Input (18), Output (4), DSP (3), Visualization (3), General (`gen_ff`, `gen_ml`, `gen_hotkeys`, `gen_tray`, `gen_crasher`), Library (20 `ml_*`), Encoder (6), Portable (6 `pmp_*`), plus SDK samples (`in_tone`, `out_null`, `dsp_test`, `gen_classicart`, `ml_iso`, `ml_xmlex`, `plLoadEx`, `burner`, `coverdirectory`, `irctell`). Details in [component-inventory.md](component-inventory.md).

## 7. Playlist, media library, metadata

- **Playlist core** (`Src/playlist`, 60 files): `Playlist`/`pl_entry` (`pl_entry.h`: filename, title, length ms, size bytes, extended info, mediahash, metahash, cloud id/status/devices, `isLocal`), operations `Clear/OnFile/AppendWithInfo/Insert/Get*/Set*/Reverse/Swap/Randomize/Remove/SortByTitle/SortByFilename/SortByDirectory` (`Playlist.h`).
- **Manager API** (`api_playlistmanager.h`): `Load`, `LoadAs`, `LoadFromDialog`, `Save`, `Copy`, `CountItems`, `GetLengthMilliseconds`, `Randomize`, `Reverse`, `LoadDirectory`, `CanLoad`, `GetExtensionList`, `GetFilterList`, `EnumExtension`; multiple playlists via `api_playlists.h`; format handlers via `svc_playlisthandler.h`.
- **Formats:** `M3ULoader/M3UWriter/M3U8Writer`, `PLSLoader/PLSWriter`, `B4SLoader/B4SWriter` in `Src/playlist`; app-side `M3u.cpp`, `Pls.cpp`, `wpl.cpp`, `wpz.cpp`, `b4s.cpp`, `asx.cpp`, `ASXv2.cpp`, `PlaylistsXML.cpp`.
- **Media library:** `ml_local` owns the local database through NDE (`Src/nde`: `Database`, `Table`, `Record`, `Field` types incl. `Int128Field`/`BinaryField`/`IndexField`, `Query`, `Filter`, `LinkedList`, `Index`), with a C API (`nde/nde_c.h`) and `api_mldb.h`; data lives under `Plugins\ml\` (album-art cache `art.dat` with Int128 hashes + binary blobs). 20 library plugins (history, playlists, devices, replay-gain, autotag, downloads, transcode, online services, …).
- **Metadata/tagging:** `Src/id3v2`, `Src/apev2`, `Src/tagz` (query/expression engine, `api_tagz.h`), `Src/albumart`, `Src/Agave/Metadata`, plus per-plugin parsers (`in_mp3`: ID3v1/ID3v2, Lyrics3, LAME/Xing, VBRI; `in_flac`, `in_vorbis`, `in_mp4`, `in_wv`).

## 8. Skins and user interface

**Two complete skin systems exist in source.**

1. **Classic (Winamp 2.x) skins** — `.wsz`/`.zip`/`.wal` archives unpacked with minizip (`Src/Winamp/Skins.cpp:110,218-246,896`), `pledit.txt` parsing (`Skins.cpp:854`), `viscolor.txt`; sprite set referenced by name in `draw.cpp` and `Winamp.rc`: `main`, `cbuttons`, `titlebar`, `playpaus`, `posbar`, `volume`, `balance`, `monoster`, `shufrep`, `text`, `numbers`, `nums_ex`, `gen`, `genex`, `eqmain`, `eq_ex`, `Eqmain_ISO`, `pledit`, `video`. Painting is GDI (`draw.cpp`, `draw_main.cpp`, `draw_eq.cpp`, `draw_pe.cpp`, `draw_mb.cpp`, `draw_sa.cpp`, `draw_vw.cpp`); window/region handling in `skinWindow.cpp`, `main_nonclient.cpp`, `dpi.cpp`, `wintheme.cpp`, `dwm.cpp`.
2. **Modern (Wasabi XML) skins** — engine in `Src/Wasabi/api/skin` (`skin.cpp`, `skinparse.h:206` `SkinParser`, `skinitem`, `skinelem`, `skinfont`, `skinfilter`, `guitree`, `xmlobject`, `nakedobject`, `objectactuator`, `regioncache`, `cursormgr`, `groupmgr`, `widgets/`), window system in `api/wnd` (`basewnd`, `rootwnd`, `virtualwnd`, `canvas`, `bltcanvas`, `bitmap`, `region`, `blending`, `PaintCanvas`, `popup`, `contextmenu`, `minibrowser`) with **platform backends `platform/win32` and `platform/osx`**, window manager in `api/wndmgr` (`container`, `layout`, `skinwnd`, `skinembed`, `animate`, `alphamgr`, `snappnt`, `autopopup`), fonts in `api/font` (`bitmapfont`, `skinfont`, `truetypefont_win32`, `truetypefont_linux`), image loading in `api/imgldr` (`imggen`: grad/osedge/poly/shadowwnd/solid). Bundled modern skins: `Src/resources/skins/{Winamp Modern,Bento,Big Bento,Nokia}` — `skin.xml` (`<WasabiXML version="1.35">` with `skininfo`, `accelerators`, element definitions in `xml/*.xml`, assets in `player/`, `window/`, `titlebar/`, `standardframe/`, `shade/`, `notifier/`) **plus Maki scripts** (`scripts/*.m` sources and compiled `.maki` bytecode), which makes modern skins programmable.
3. **Script objects:** `Src/Wasabi/api/script` exposes GUI objects to scripts (`c_guiobject`, `c_layout`, `c_container`, `c_slider`, `c_text`, `c_checkbox`, `c_edit`, `c_group`, `objcontroller`).
4. **Embedded browser / automation:** `Src/omBrowser` (CEF), `Src/Components/wac_browser`, minibrowser window (`mb.cpp`, `mbui.cpp`, `draw_mb.cpp`), `Src/nprt_plugin` (Gecko NPAPI plugin), JSAPI/JSAPI2 COM automation (`JSAPI2_*.cpp`), `Src/Winamp/Browser.cpp`.
5. **Cross-platform reach of the toolkit:** Wasabi/bfc/playlist carry Xcode projects and osx/linux platform code; the *application shell* and every bundled plugin are Windows-only.

## 9. Networking and online services

- **HTTP stack:** `Src/replicant/jnetlib` (+ `Src/Winamp/Http.cpp`, `jnetcom.cpp`, `HTTPRetrieveFile.cpp`); TLS via the pinned OpenSSL 1.0.1u.
- **Discovery/UPnP:** `Src/replicant/ssdp`.
- **Wasabi components:** `wac_network`, `wac_downloadManager`, `wac_playlists`, `wac_browser`.
- **Online features:** `Src/auth` (account login), `ml_online`, `ml_wire`, `ml_hotmixradio`, `ml_fanzone`, `ml_downloads`, `ml_nft`, `Src/gracenote` (**prebuilt** CDDB/MusicID DLLs — no source), SHOUTcast server (`dsp_sc`, `sc_serv3`), update service (`updateService.cpp`, `verchk.cpp`).

## 10. Configuration and persistence

- **Primary config:** INI files. `winamp.ini` accessed through INI wrapper macros (`_r_i("allowcompat", 0)` in `main.cpp`), `paths.ini` via `LoadPathsIni()`/`PathsINI.cpp`; `Config.cpp` (1,250 lines) owns defaults and migration; `registry.cpp` covers registry-backed settings. Plugins receive the INI path via `IPC_GETINIFILE` (334) and the INI directory via `IPC_GETINIDIRECTORY`.
- **Playlist persistence:** M3U/M3U8/PLS/B4S/WPL/WPZ/ASX writers + `PlaylistsXML.cpp`.
- **Library persistence:** NDE databases under `Plugins\ml\`.
- **Media library/playlist state, window positions, skin selection, plugin enablement** all live in INI files; there is no database-backed application state.

## 11. Operating-system-specific surface

Win32 windowing/GDI, DirectSound/WASAPI/waveOut/ACM, DirectShow/DirectDraw/D3D9, COM/Automation (`ApplicationCOM.cpp`, `MediaCoreCOM.cpp`, `Elevator` COM `IFileTypeRegistrar` for file-type registration), DDE (`Dde.cpp`), shell/tray integration (`SYSTRAY.cpp`, `gen_tray`), taskbar/dwm (`dwm.cpp`), DPI (`dpi.cpp`), NSIS installer, per-user INI paths, safe mode, compatibility-mode detection.

## 12. Tests, CI, documentation

- **No test suite.** The only test-like artifacts are `Src/mp3-mpg123/test/test_adts_mpg123.cpp` and SDK sample plugins (`in_tone`, `out_null`, `dsp_test`, …).
- **No CI configuration** (no `.github`, no AppVeyor/Azure Pipelines files).
- **Docs:** `README.md` (build prerequisites), `LICENSE.md`, `Src/Winamp/whatsnew.txt`; no architecture or contributor documentation.

## 13. Legal constraints

`LICENSE.md` (WCL 1.0) grants viewing/study and **private** modification, but forbids distributing modified versions, forking, and sublicensing; contributions are assigned to Winamp; trademarks are not licensed (§13); governing law Belgium (§17). Consequences for this project are recorded in [ADR-0001](adr/0001-project-separation-and-clean-room.md) and the [assessment](assessment.md#7-risks-and-unknowns).

## 14. Verified gaps and non-existent features

| Claim often assumed | Reality in this tree |
|---|---|
| "Modern skin engine is closed source" | **False** — the Wasabi XML skin engine, widget set, window system and Maki script bindings are in `Src/Wasabi/api/{skin,wnd,wndmgr,font,imgldr,script}` |
| "Crossfade is a core feature" | Only in `out_ds`; disabled-by-design conflict with gapless; absent from `out_wasapi`/`out_wave`/`out_disk` |
| "Sample-rate conversion is a player feature" | Delegated to Windows ACM (`Resampler.h`) |
| "Playback speed / pitch control" | No tempo/pitch DSP found in the tree |
| "Replay gain" | Analysis code exists (`Src/ReplayGainAnalysis`, `ml_rg`); application is delegated to input plugins via `IN_MODULE_FLAG_REPLAYGAIN*` |
| "Classic module player (MOD/S3M/XM)" | `in_mod` is a solution folder only; `in_mod-openmpt` (libopenmpt) is the built project |
| "Wasabi1 GUI is Windows-only" | Window layer has `osx` and `win32` backends; fonts have `linux` and `win32` backends; but no Linux window backend and no macOS application shell |
| Tests / CI / contributor docs | Absent |
