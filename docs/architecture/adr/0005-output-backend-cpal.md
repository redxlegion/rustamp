# ADR-0005 — Output backend: cpal with a sink abstraction

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

The engine needs an audio output that works on Windows, Linux (Wayland/X11, ALSA/PipeWire/PulseAudio/JACK) and macOS, with device enumeration, stable device identity, low-latency callbacks, thread-priority control and a device-free path for CI. Upstream ships four output plugins (`out_ds`, `out_wasapi`, `out_wave`, `out_disk`) selected by a preload list plus a directory scan (`Src/Winamp/Out.cpp`), with per-plugin behaviour differences (only `out_ds` implements fades/gapless).

Verified on 2026-12-20: cpal 0.18.2 (MSRV 1.85) provides WASAPI/CoreAudio/ALSA by default and feature-gated `pipewire`, `pulseaudio`, `jack`, `asio`, plus a `realtime` feature (audio thread priority) and `custom` host/device/stream traits.

## Decision

- `wa-audio` defines `OutputSink` (open/start/stop/latency); the engine never names a backend.
- `wa-output-cpal` implements it with cpal. Linux host selection is configurable (default ALSA; `pipewire`/`pulseaudio`/`jack` behind features); Windows uses WASAPI with optional ASIO; macOS uses CoreAudio.
- A `NullSink` in `wa-audio` consumes frames at real-time pace (or as fast as configured) so tests and CI need no device.
- Devices are identified by cpal's stable `DeviceId`; the selection is persisted in config and revalidated on startup (fall back to the default device with a warning event).
- The `realtime` feature is enabled where supported to raise callback thread priority.
- Buffer policy: use the device's default buffer size unless configured; prebuffer target ≈ 150 ms; underruns increment a counter and emit an event rather than logging from the callback.
- Device errors from the cpal error callback are converted into engine events; recovery (reopen with backoff, resync position, fall back to default device) is engine logic (M7).

## Consequences

- One behaviour model across backends; gapless/crossfade no longer depend on the output plugin.
- Host-specific quirks (buffer-size negotiation, ALSA blocking behaviour, PipeWire latency reporting) are contained in one crate.
- Feature flags control binary size and platform requirements; Linux packaging must enable the intended hosts.
- cpal's callback contract differs per host; we normalise it behind `OutputSink` and test with `NullSink` plus optional device smoke tests.

## Alternatives considered

- **`portaudio`** — mature and broad, but FFI with per-platform build requirements and a C dependency. Rejected.
- **Direct platform crates (`alsa`, `libpulse`, `windows` WASAPI, `coreaudio`)** — maximum control, three times the surface area and testing burden. Rejected; cpal covers the required hosts.
- **`rodio`/`kira`** — they own the pipeline (conflicts with ADR-0003). Rejected.
