# Legacy Winamp plugin feasibility study

Status: feasibility study only. No legacy-plugin support is implemented
in M6, and no binary-compatibility promise is made until a prototype is
exercised against real plugins.

## Question

Can classic Winamp 2.x/5.x plugins (`in_*.dll`, `out_*.dll`,
`dsp_*.dll`, `vis_*.dll`, `gen_*.dll`) run against this reimplementation,
and if so, in what shape?

## Upstream surface (surveyed)

All headers live in the upstream tree at `Src/Winamp/`; sizes and
counts below are from that tree.

| Header | Struct | Version constant | Factory export |
|---|---|---|---|
| `IN2.H` (190 lines) | `In_Module` | `IN_VER` `0x101` (old `0x100`; Unicode variant sets `IN_UNICODE` `0x0F000000`) | `winampGetInModule2()` |
| `OUT.H` (131 lines) | `Out_Module` | `OUT_VER` `0x10` (`OUT_VER_U` `0x11` for Unicode) | `winampGetOutModule()` |
| `DSP.H` (79 lines) | `winampDSPModule` / `winampDSPHeader` | `DSP_HDRVER` `0x20` (`0x22` with HWND) | `winampDSPGetHeader2` |
| `VIS.H` (95 lines) | `winampVisModule` / `winampVisHeader` | `VIS_HDRVER` `0x101` (`0x102` with HWND) | `winampVisGetHeader` |
| `GEN.H` (85 lines) | `winampGeneralPurposePlugin` | `GPPHDR_VER` `0x10` (`0x11` Unicode) | `winampGetGeneralPurposePlugin` |

### Input plugins (`In_Module`)

Fields: `version`, `description`, `hMainWindow`, `hDllInstance`,
`FileExtensions` (NUL-separated `ext\0description` pairs),
`is_seekable`, `UsesOutputPlug`/`flags` (`IN_MODULE_FLAG_USES_OUTPUT_PLUGIN`
1, `IN_MODULE_FLAG_EQ` 2, `IN_MODULE_FLAG_REPLAYGAIN` 8,
`IN_MODULE_FLAG_REPLAYGAIN_PREAMP` 16), then function pointers:
`Config`, `About`, `Init`, `Quit`, `GetFileInfo`, `InfoBox`,
`IsOurFile`, `Play`, `Pause`, `UnPause`, `IsPaused`, `Stop`,
`GetLength`, `GetOutputTime`, `SetOutputTime`, `SetVolume`, `SetPan`,
`SAVSAInit`, `SAVSADeInit`, `SAAddPCMData`, `SAGetMode`, `SAAdd`,
`VSAAddPCMData`, `VSAGetMode`, `VSAAdd`, `VSASetInfo`, `dsp_isactive`,
`dsp_dosamples`, `EQSet`, `SetInfo`, plus the host-filled `outMod`
pointer and a `service` pointer (`api_service`, the Wasabi service
system).

### Output plugins (`Out_Module`)

Fields: `version`, `description`, `id`, `hMainWindow`,
`hDllInstance`, then `Config`, `About`, `Init`, `Quit`, `Open`
(sample rate, channels, bits, buffer length, pre-buffer),
`Close`, `Write` (non-blocking, `len <= 8192`), `CanWrite`,
`IsPlaying`, `Pause`, `SetVolume`, `SetPan`, `Flush`,
`GetOutputTime`, `GetWrittenTime`. A separate optional export
`winampGetOutModeChange` notifies the plugin when it becomes or stops
being the active output.

### DSP plugins (`winampDSPModule`)

`description`, `hwndParent`, `hDllInstance`, `Config`, `Init`,
`ModifySamples(this_mod, short *samples, int numsamples, int bps,
int nch, int srate)` returning the number of samples to write — no
more than twice, no less than half of `numsamples` — `Quit`,
`userData`. The header adds `getModule(int)` and `sf(int key)`.

### Vis plugins (`winampVisModule`)

`description`, `hwndParent`, `hDllInstance`, `sRate`, `nCh`,
`latencyMs`, `delayMs`, `spectrumNch`, `waveformNch`,
`spectrumData[2][576]` and `waveformData[2][576]` (`unsigned char`),
`Config`, `Init`, `Render` (0 = ok, 1 = end vis), `Quit`, `userData`.
The host fills the data arrays; the plugin draws into them (or draws
its own window in the `Init`/`Render` model).

### General plugins (`winampGeneralPurposePlugin`)

`version`, `description`, `init`, `config`, `quit`, `hwndParent`,
`hDllInstance`. Lifecycle only; behaviour is entirely up to the
plugin, usually by subclassing windows or registering with the
Wasabi service system.

### `WM_WA_IPC`

`wa_ipc.h` defines `WM_WA_IPC` as `WM_USER` and 305 `IPC_*`
constants. `ipc.cpp` (1632 lines) dispatches on them with 234 `case`
sites. Plugins talk to the host by sending
`SendMessageW(hwnd_winamp, WM_WA_IPC, param, IPC_*)`. The `IPC_*`
surface is the host's public API: version queries, playlist
inspection and mutation, playback control, output-time queries,
`IPC_GET_API_SERVICE` (Wasabi), and many more.

## 32-bit host-process feasibility

Legacy plugins are 32-bit DLLs using `__cdecl` and `HWND`/`HINSTANCE`
handles. They cannot be loaded into the 64-bit host process. The
feasible shape is a separate 32-bit host process:

1. **i686 build of the host.** A Rust `i686-pc-windows-msvc` build
   loads the DLLs with `LoadLibrary`/`GetProcAddress` (the same
   `libloading` approach as `wa-plugin-host`), resolves the factory
   export, and reads the `#[repr(C)]` table. Struct layout on i686 is
   the native 32-bit layout the headers assume; `char*`, `int` and
   pointer fields must be reproduced exactly.
2. **Message-only window.** The host creates a message-only window
   (`HWND_MESSAGE`) and dispatches `WM_WA_IPC` itself, implementing a
   subset of the 305 `IPC_*` codes (see below). Plugins pass the
   host's `hMainWindow` to their `Config`/`About` calls; a
   message-only window cannot host real dialogs, so `Config`/`About`
   are best-effort: the host can create a real top-level window for
   the plugin to use, or report the configuration entry as
   unavailable. This is the main UX risk for input/output plugins,
   which commonly expose configuration dialogs.
3. **`WM_WA_IPC` emulation subset.** A legacy bridge only needs the
   messages real plugins actually send. The plausible minimal subset
   is: `IPC_GETVERSION`, `IPC_GETVERSIONSTRING`,
   `IPC_IS_SAFEMODE`, `IPC_ISPLAYING`, `IPC_GETOUTPUTTIME`,
   `IPC_JUMPTOTIME`, `IPC_ENQUEUEFILE`, `IPC_PLAYFILE`,
   `IPC_SETPLAYLISTPOS`, `IPC_GETPLAYLISTCOUNT`,
   `IPC_GETPLAYLISTFILE`, `IPC_GET_DISPLEN`/`IPC_GET_DISPTIME`
   (display time), and `IPC_GET_API_SERVICE` returning failure
   (Wasabi services are out of scope, so service plugins cannot
   work). Everything else can answer "unsupported" until a real
   plugin is observed needing it.
4. **Threading.** Input plugins run their own decode thread and call
   the host-filled `outMod` (an `Out_Module` shim the host supplies),
   `dsp_dosamples` (bridged to the host's DSP chain) and the
   `SAAdd`/`VSAAdd` vis callbacks. Output plugins are called from the
   host's output thread via `Write`/`CanWrite`. The host must respect
   these contracts (non-blocking `Write`, `CanWrite` never decreasing
   except on `Write`/`Close`) or plugins misbehave.

## Category feasibility

| Category | Feasible? | Notes |
|---|---|---|
| DSP | Yes | Pure data: `ModifySamples` on `short` buffers, ½×–2× growth. No window needed except `Config`. |
| Vis | Yes | `Render` fills `unsigned char` arrays; `Config`/`Init` window handling is the only complication. |
| Input | Yes, with a shim | Needs the host-supplied `Out_Module`, `dsp_dosamples`, and `SAAdd`/`VSAAdd` callbacks; `Config`/`About` dialogs need a real window. |
| Output | Yes | `Open`/`Write`/`Close`/`CanWrite` plus `GetOutputTime`/`Flush`; the host drives the pull. |
| General | Best-effort only | Lifecycle (`init`/`config`/`quit`) can be honoured, but most general plugins subclass windows or use Wasabi services. Wasabi service plugins are out of scope. |

## Recommendation

**Conditional go**, in two tiers:

1. **DSP and vis first.** These are pure data paths with no window
   dependency, and they exercise the 32-bit host, table validation
   and IPC subset without the `Out_Module` shim. Prototype against
   one known DSP plugin and one known vis plugin before claiming
   compatibility.
2. **Input and output second.** Requires the `Out_Module` shim,
   `dsp_dosamples` bridging and dialog hosting; prototype against
   one known input and one known output plugin.
3. **General plugins: load-and-init only.** No promise of
   behaviour; Wasabi service plugins are out of scope.

**No binary-compatibility promise is made** until a prototype is
exercised against real plugins. The most likely failure modes are
struct-layout mismatches on i686, plugins that subclass the main
window or hook `WM_WA_IPC` themselves, and plugins that depend on
Wasabi services (`IPC_GET_API_SERVICE`).

## Effort estimate

Roughly 2–4 weeks of focused work for the first tier (DSP + vis):
about a week for the 32-bit host process and IPC subset, a week for
the DSP/vis adapters and table validation, and a week for testing
against real plugins. Input/output support adds roughly another
1–2 weeks for the `Out_Module` shim and dialog hosting.
