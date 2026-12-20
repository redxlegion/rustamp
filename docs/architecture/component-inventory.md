# Component Inventory — Winamp Desktop Source

Source of truth for "what exists, what it does, what it depends on". Companion documents: [current-state.md](current-state.md) (architecture), [feature-matrix.md](../compatibility/feature-matrix.md) (rewrite mapping), [migration-roadmap.md](migration-roadmap.md).

Survey basis: `community` @ `0954e03b`, read-only, 2026-12-20. "Verified" means read from source in this survey; "name-derived" means inferred from directory/project name plus linked libraries.

## 1. Application shell — `Src/Winamp` (project `winampv6`, 386 files)

| Subsystem | Key files | Responsibility | Notes for the rewrite |
|---|---|---|---|
| Startup / lifecycle | `main.cpp` (`WinMain`:508), `main_init.cpp` (`main_Create`:107, `InitInstance`:237), `main_close.cpp`, `install.cpp` | Process init, config bootstrap, window creation, shutdown | Startup order matters (config → paths → cmdline → window) |
| Window & input | `main_wndproc.cpp`, `main_mouse.cpp`, `main_buttons.cpp`, `main_nonclient.cpp`, `main_timer.cpp`, `main_display.cpp`, `main_command.cpp`, `skinWindow.cpp`, `Ui.cpp` | Main window procedure, hit-testing, buttons, titlebar/regions, timers, display (time/bitrate/kHz) | Classic window is a hand-drawn, region-based Win32 window |
| Playback control | `Play.cpp`, `In.cpp`, `InW.cpp`, `Out.cpp`, `Jump.cpp`, `PlayQueue.cpp`, `DecodeFile.cpp` | Play/pause/stop/seek orchestration, input/output plugin loading and switching, queue, decode-to-file | Decoder-driven push model (see current-state §5) |
| DSP / EQ / analysis | `DSP.cpp`, `Eq.cpp`, `eq10dsp.h`, `Equi.cpp`, `SA.cpp`, `SABuffer.h`, `FFT.cpp`, `classic_vis.cpp`, `vu.cpp`, `Resampler.cpp`, `ResamplingReader.h` | DSP plugin chain, 10-band EQ, spectrum/waveform taps, VU meters, ACM resampling | `eq10dsp.h` is the reference for band centres/gains |
| IPC / automation | `ipc.cpp` (1,632 lines), `wa_ipc.h`, `FRONTEND.H`, `wa_dlg.h`, `Dde.cpp`, `ApplicationCOM.cpp`, `MediaCoreCOM.cpp`, `JSAPI*.cpp`, `JSAPI2_*.cpp` | `WM_WA_IPC` API, `WM_COPYDATA`, DDE, COM automation, JavaScript bridge | External API surface a compatibility layer must emulate |
| Configuration | `Config.cpp` (1,250), `PathsINI.cpp`, `registry.cpp`, `paths.cpp`, `Options.cpp`, `options_*.cpp` (≈20 files) | INI read/write, defaults, option dialogs | INI schema is the migration source for user settings |
| Playlist (app side) | `PlayList.cpp` (2,125), `Pledit.cpp`, `M3u.cpp`, `Pls.cpp`, `wpl.cpp`, `wpz.cpp`, `b4s.cpp`, `asx.cpp`, `ASXv2.cpp`, `MergePlaylist.cpp`, `WinampPlaylist.h` | Main playlist editor behaviour, legacy format I/O, directory loading | Format list drives the Rust playlist importers |
| Metadata / tags | `Metadata.cpp`, `FileInfo.cpp`, `ExtendedInfo.cpp`, `ExtendedReader.h`, `tagz.cpp`, `TagProvider.cpp`, `AlbumArtRetrieval.cpp` | Tag access, extended info, album art retrieval, tagz expressions | `tagz` is a query/expression engine, not just a parser |
| Skins (classic) | `Skins.cpp` (942), `draw.cpp`, `draw_main.cpp`, `draw_eq.cpp`, `draw_pe.cpp`, `draw_mb.cpp`, `draw_sa.cpp`, `draw_vw.cpp`, `SkinUtils.cpp`, `SkinBitmapElement.cpp`, `SkinColorElement.cpp`, `SkinCursorElement.cpp`, `SkinElementAlias.cpp`, `options_skin.cpp` | `.wsz`/`.zip`/`.wal` unpacking (minizip), sprite painting, skin selection | Reference implementation for classic skin geometry |
| Video | `VideoOutput*.cpp`, `vid_d3d.cpp`, `vid_ddraw.cpp`, `vid_gdi+.cpp`, `vid_overlay.cpp`, `vid_none.cpp`, `video.cpp`, `videoui.cpp`, `fullscreen.cpp`, `VideoOSD.cpp` | Video rendering paths | Out of scope (audio-focused rewrite) |
| Online / browser | `Http.cpp`, `HTTPRetrieveFile.cpp`, `jnetcom.cpp`, `Browser.cpp`, `BrowserCOM.cpp`, `mb.cpp`, `mbui.cpp`, `draw_mb.cpp`, `updateService.cpp`, `verchk.cpp`, `AdData.cpp`, `FeedBase.cpp` | HTTP, minibrowser, update checks, ads/feeds | Minibrowser/ads are non-goals |
| Burning / devices | `BurnManager.cpp`, `burn.cpp`, `bookmark.cpp`, `stats.cpp`, `GammaManagerAPI.cpp`, `GammaFilter.cpp` | CD burning, bookmarks, statistics, gamma | Non-goals for milestones 1–7 |
| Plugin hosting | `gen.cpp`, `ServiceFactory.cpp`, `ServiceManager.cpp`, `LazyServiceFactory.cpp`, `W5S.cpp`, `Wasabi.cpp`, `SysCallbacks.cpp`, `MemoryManager.cpp` | General plugin loading, Wasabi service hosting, `.w5s` components | Two plugin generations coexist |

## 2. Wasabi toolkit — `Src/Wasabi` (portable C++, Xcode project present)

| Component | Path | Responsibility | Verified |
|---|---|---|---|
| bfc | `Src/Wasabi/bfc` | Foundation classes: `dispatch.h` (Dispatchable), `critsec`, `memblock`, `node`, `depend`, `loadlib`, `draw/`, `file/` | yes |
| Service registry | `api/service` | `api_service` (FOURCC/GUID registry, lock/release), `waServiceFactory*`, `svc_*` service bases, lazy factories, `SvcNotify` lifecycle | yes |
| Skin engine | `api/skin` | `SkinParser` (`skinparse.h:206`), `skin`, `skinitem`, `skinelem`, `skinfont`, `skinfilter`, `guitree`, `xmlobject`, `nakedobject`, `objectactuator`, `regioncache`, `cursormgr`, `groupmgr`, `gammamgr`, `widgets/` (≈90 widget classes incl. `wa2/`, `xui*`) | yes |
| Window system | `api/wnd` | `basewnd`, `rootwnd`, `virtualwnd`, `canvas`, `bltcanvas`, `bitmap`, `region`, `blending`, `PaintCanvas`, `popup`, `contextmenu`, `minibrowser`, `accessible`; backends `platform/win32`, `platform/osx`; ~35 window classes in `wndclass/` | yes |
| Window manager | `api/wndmgr` | `container`, `layout`, `skinwnd`, `skinembed`, `animate`, `alphamgr`, `snappnt` (snapping), `autopopup`, `appcmds`, `msgbox`, `resize` | yes |
| Fonts | `api/font` | `bitmapfont`, `font`, `skinfont`, `truetypefont_win32`, `truetypefont_linux`, `FontCreator`, `svc_fontI` | yes |
| Image loading | `api/imgldr` | `imgldr`, `imggen` (`grad`, `osedge`, `poly`, `shadowwnd`, `solid`), `winbmp` | yes |
| Script objects | `api/script` | `objcontroller`, `c_script/*` (`c_guiobject`, `c_layout`, `c_container`, `c_slider`, `c_text`, `c_checkbox`, `c_edit`, `c_group`), `rootobj` | yes |
| Other APIs | `api/{application,config,console,core,dependency,filereader,locales,memmgr,metrics,syscb,timer,util,wac,xml}` | App services, config items/attributes, filereader (incl. `zip/zipread.cpp`), localization, memory, metrics, callbacks, timers, XML | yes |
| `Lib/*.mi` | `Src/Wasabi/Lib` | C++ headers defining standard internal objects (`config.mi`, `core.mi`, `std.mi`, `winampconfig.mi`, …) | yes |

## 3. Agave service layer — `Src/Agave`

| Service | Path | Responsibility |
|---|---|---|
| Config | `Config` | Configuration service API |
| Metadata | `Metadata` | Metadata service API |
| AlbumArt | `AlbumArt` | Album art API (`api_albumart.h`, used by app + `gen_classicart`) |
| DecodeFile | `DecodeFile` | `ifc_audiostream` — decode-to-file/stream abstraction |
| Encode | `Encode` | Encoder service API |
| Language | `Language` | Localization |
| Queue | `Queue` | Play queue service |
| Random | `Random` | Random number service |
| URIHandler | `URIHandler` | URI scheme handling |
| ExplorerFindFile | `ExplorerFindFile` | Shell file discovery |
| PlaylistColouriser | `PlaylistColouriser` | Playlist colouring rules |
| Component | `Component` | Component registration |

## 4. Playlist — `Src/playlist` (60 files, Xcode project present)

| Component | Files | Responsibility |
|---|---|---|
| Model | `Playlist.h/.cpp`, `pl_entry.h/.cpp`, `plstring.*`, `SPlaylist*` | Entry fields (filename, title, length ms, size, extended info, mediahash, metahash, cloud id/status/devices, `isLocal`), list operations, sort/reverse/randomize |
| Manager | `PlaylistManager.*`, `api_playlistmanager.h`, `api_playlists.h`, `factory_*` | Load/Save/Copy/Count/Length/LoadDirectory/CanLoad/extension enumeration; multiple playlists |
| Format handlers | `svc_playlisthandler.h`, `Handler.*`, `M3ULoader`, `M3UWriter`, `M3U8Writer`, `PLSLoader`, `PLSWriter`, `B4SLoader`, `B4SWriter` | Pluggable playlist formats |
| Scripting/COM | `JSAPI2_Playlist*.cpp`, `ScriptObject*` | Automation surface |

## 5. Database — `Src/nde` (Nullsoft Database Engine)

`Database`, `Table`, `Record`, `Field` (+ `IntegerField`, `Int64Field`, `Int128Field`, `BinaryField`, `ColumnField`, `FilenameField`, `IndexField`), `Index`, `Query`, `Filter`, `LinkedList`, `CRC`, `NDEString`, C API `nde_c.h`. Used by `ml_local` and friends; on-disk files under `Plugins\ml\` (e.g. `art.dat` album-art cache keyed by Int128 hashes).

## 6. Utility and support libraries

| Library | Path | Purpose | Verified |
|---|---|---|---|
| nu | `Src/nu` | Nullsoft utilities: string/auto-char conversions, thread pool, containers | yes (`nu/AutoChar.h`, `nu/threadpool/ThreadPool.h` used by app) |
| pfc | `Src/pfc` | Portable foundation classes (strings, containers, threading) | yes (dir present) |
| nsutil | `Src/nsutil` | Shared plugin utilities | name-derived |
| nswasabi | `Src/nswasabi` | Wasabi helpers for plugins | name-derived |
| tataki | `Src/tataki` | Media/tag abstraction used by plugins | name-derived |
| replicant | `Src/replicant` | `nx` (XML), `nu`, `jnetlib` (HTTP), `ssdp` (UPnP), `metadata` | yes (subdirs) |
| xml | `Src/xml` | XML parser | yes |
| filereader | `Src/filereader` | Buffered/async file reading abstraction | yes |
| timer, config, auth, albumart, apev2, id3v2, tagz, pcm, adpcm, alac, aacdec, aacdec-mft, aacPlus, mp3-mpg123 | `Src/*` | Timers, config, login, album art, tag formats, PCM/ADPCM/ALAC/AAC/MP3 decode helpers | yes (dirs) |
| WAT | `Src/WAT` | Small string/filesystem conversion helpers | yes (`WAT.h` comments) |
| wbm | `Src/wbm` | Wasabi binary manifest tooling / service manager (`WbmSvcMgr`) | yes |
| Elevator | `Src/Elevator` | COM server exposing `IFileTypeRegistrar` (file-type registration) | yes (`Elevator.idl`) |
| nprt_plugin | `Src/nprt_plugin` | Gecko NPAPI browser plugin (Winamp detection/control from web pages) | yes (`np_entry.cpp`, `gecko/`) |
| omBrowser | `Src/omBrowser` | CEF-based embedded browser | name-derived + dir |
| burnlib | `Src/burnlib` | CD burning library | name-derived |
| devices | `Src/devices` | Device management service | name-derived |
| ReplayGainAnalysis | `Src/ReplayGainAnalysis` | ReplayGain loudness analysis | name-derived |
| ns-eel / ns-eel2 | `Src/ns-eel`, `Src/ns-eel2` | EEL expression/script VM used by AVS and MilkDrop | yes (dirs; AVS/MilkDrop dependency) |

## 7. Plugins — `Src/Plugins`

### 7.1 Input (18)

| Plugin | Formats / role | Evidence |
|---|---|---|
| `in_mp3` | MP3 (MP1/2/3), ID3v1/v2, Lyrics3, Xing/LAME/VBRI, gapless trimming; own `DecodeThread` | verified |
| `in_wave` | WAV/PCM | name-derived |
| `in_flac` | FLAC | name-derived |
| `in_vorbis` | Ogg Vorbis | name-derived |
| `in_mp4` | MP4/M4A (AAC, ALAC) via `Src/aacdec`, `Src/alac`, libmp4v2 | name-derived + linked libs |
| `in_wv` | WavPack | verified (`wavpack` references) |
| `in_cdda` | CD audio (libdiscid present) | name-derived + lib |
| `in_midi` | MIDI (DirectMusic: `out_dmusic.cpp`) | verified (file) |
| `in_mod-openmpt` | Tracker modules via libopenmpt | verified (project + lib) |
| `in_mod` | Classic module player — **solution folder only, not built** | verified (sln) |
| `in_avi`, `in_mkv`, `in_flv`, `in_nsv`, `in_swf` | Video containers (NSV uses `Src/nsv`, `nsvdec_vp3/5/6`) | name-derived |
| `in_dshow` | Generic DirectShow input | name-derived |
| `in_linein` | Line-in capture | name-derived |
| `in_wmvdrm` | Windows Media DRM | name-derived |

### 7.2 Output (4)

| Plugin | Role | Evidence |
|---|---|---|
| `out_ds` | DirectSound; **fades/crossfade + gapless hints** (`wa2.cpp`, `ds_ipc.h`), buffer-size config | verified |
| `out_wasapi` | WASAPI | verified (project) |
| `out_wave` | waveOut | verified (preload list) |
| `out_disk` | Write audio to disk | verified (preload list) |

### 7.3 DSP (3) and Visualization (3)

| Plugin | Role | Evidence |
|---|---|---|
| `dsp_sps` | "Nullsoft Signal Processing Studio DSP" | verified (`res.rc:192`) |
| `dsp_sc` | SHOUTcast server (encoder-side) | verified (`main.cpp:1277` "Unnamed Server") |
| `sc_serv3` | SHOUTcast server v3 | name-derived |
| `vis_avs` | Advanced Visualization Studio (EEL-scripted) | verified |
| `vis_milk2` | MilkDrop 2 | verified |
| `vis_nsfs` | "Nullsoft Tiny Fullscreen" | verified (`Svis.cpp:145`) |

### 7.4 General (5), Library (20), Encoder (6), Portable (6), SDK (10)

| Category | Members |
|---|---|
| General | `gen_ff` (modern frontend/Wasabi host), `gen_ml` (media library host), `gen_hotkeys`, `gen_tray`, `gen_crasher` |
| Library | `ml_local` (local DB), `ml_playlists`, `ml_history`, `ml_devices`, `ml_rg` (replay gain), `ml_autotag`, `ml_disc`, `ml_downloads`, `ml_impex`, `ml_iso`(SDK), `ml_nft`, `ml_nowplaying`, `ml_online`, `ml_plg`, `ml_pmp`, `ml_transcode`, `ml_webdev`, `ml_wire`, `ml_bookmarks`, `ml_fanzone`, `ml_hotmixradio` |
| Encoder | `enc_lame`, `enc_flac`, `enc_vorbis`, `enc_wav`, `enc_wma`, `enc_fhgaac` |
| Portable | `pmp_usb`, `pmp_ipod`, `pmp_android`, `pmp_activesync`, `pmp_njb`, `pmp_p4s`, `pmp_wifi` |
| SDK samples | `in_tone`, `out_null`, `dsp_test`, `gen_classicart`, `ml_iso`, `ml_xmlex`, `plLoadEx`, `burner`, `coverdirectory`, `irctell` |

## 8. Vendored third-party dependencies

| Dependency | Location | Role |
|---|---|---|
| Intel IPP 6.1.1.035 | `Src/external_dependencies/intel_ipp_6.1.1.035` | Signal processing (MP3 decode path) |
| DirectX 9 SDK (2010) | `Src/external_dependencies/microsoft_directx_sdk_2010` | DirectSound/DirectDraw/D3D9 |
| libopenmpt | `Src/external_dependencies/openmpt-trunk` | Module/tracker playback |
| libmp4v2 | `Src/external_dependencies/libmp4v2` | MP4 container |
| giflib, libdiscid, cpr | `Src/external_dependencies/*` | GIF decoding, CD disc IDs, HTTP |
| libvpx 1.8.2 (fork), mpg123, OpenSSL 1.0.1u | `Src/winampAll/*.7z`, build scripts | VP8/VP9, MP3, TLS |
| Gracenote CDDB/MusicID | `Src/gracenote/*.dll` | **Prebuilt binaries**, no source |
| vcpkg ports | `vcpkg-ports/` | spdlog, zlib, pthread, restclient-cpp, openssl, mpg123, mp3lame, minizip, libvpx, libvorbis, libsndfile, … |
| minizip | via vcpkg / `minizip/unzip.h` | Skin archive unpacking |
| FreeType | `Src/freetypewac` | TrueType rendering for Wasabi |

## 9. Build, release, and repo tooling

| Item | Path | Role |
|---|---|---|
| Solution | `winampAll_2019.sln` | 150 projects + 41 folders |
| Build scripts | `Src/winampAll/*.cmd` | x86/x64 Debug/Release builds, dependency unpacking, OpenSSL builds |
| Release automation | `Src/Mastering/` | Installer/mud/orb/wadetect/wbm/webdev builds, beta channel XML |
| Installer | `Src/installer` | NSIS |
| Repo scripts | `automate-git.py`, `vcpkg_version_finder.py`, `install-packages.cmd`, `cef_x86.bat` | Dependency and repo automation |
| Agent | `Src/winampa` | Tray agent executable |

## 10. Observed dependency rules

1. **Plugins depend on the SDK headers, not the app**: `IN2.H`, `OUT.H`, `DSP.H`, `VIS.H`, `GEN.H`, `wa_ipc.h` are copied/adapted into plugin trees (e.g. `Src/Plugins/Input/in_wv/wasabi/Winamp/wa_ipc.h`).
2. **App depends on Wasabi + Agave + playlist + NDE**; Wasabi depends on bfc; Agave interfaces are Dispatchable and versioned by GUID.
3. **Input plugins own audio threads**; output plugins own device threads; the app only injects callbacks (`dsp_dosamples`, `EQSet`, `SA*`/`VSA*`) and issues control calls.
4. **Format handling is pluggable at three levels**: input plugins (codecs), `svc_playlisthandler` (playlists), Wasabi services (everything else).
5. **Cross-platform code exists only in Wasabi/bfc/playlist** (osx/linux backends, Xcode projects); the app shell and all bundled plugins are Windows-only.
