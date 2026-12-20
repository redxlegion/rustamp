# ADR-0003 — The engine owns the decode loop, mixer and clock

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Upstream Winamp uses a **decoder-driven push** model: each input plugin spawns its own decode thread and pushes PCM into an output plugin through a byte-oriented API (`Out_Module::Write` ≤ 8192 bytes, `CanWrite` backpressure), while the application injects DSP/EQ/visualization callbacks into the input plugin (`In_Module::dsp_dosamples`, `EQSet`, `SAAddPCMData`). Consequences observed in the source:

- Crossfade and gapless exist only in `out_ds` (`Src/Plugins/Output/out_ds/wa2.cpp`), and fades disable gapless by design.
- Sample-rate conversion is delegated to Windows ACM (`Src/Winamp/Resampler.h`).
- There is no central mixer, so features like playback speed, device recovery or a second source for crossfade have nowhere to live.

## Decision

Invert the model: **`wa-audio` owns the decode loop, the mixer, the resampler and the position clock.** Codecs and outputs become replaceable implementations behind traits.

- Decode thread: pulls frames from a `Decoder`, converts to `f32`, resamples to the device rate, applies the DSP chain, and writes into a preallocated SPSC ring buffer.
- Output callback: reads from the ring buffer only. No allocation, no locks, no logging, no IO. Underrun → silence + atomic counter + event.
- Control into the real-time path is atomics only (volume, pan, pause, seek generation) plus a preallocated flush marker.
- Seek is coordinated: coordinator bumps a seek generation → decode thread seeks the decoder, flushes the resampler, marks the ring for flush → callback drops stale audio and resets its frame counter.
- Gapless: the output stream stays open across track boundaries; the mixer appends the next source's frames without a device restart. Exact frame counts come from the decoder (`StreamFormat::frames`), with encoder-delay trimming handled in the codec layer.
- Crossfade: the mixer holds up to two sources (active + fading); the second slot is allocated at session start, not during playback.
- Position: frames consumed by the device + seek base, minus reported device latency where available.

## Consequences

- Gapless, crossfade, speed control, replay-gain and device recovery become engine features instead of per-plugin accidents, and behave identically on every backend.
- The classic DSP contract (a stage may return ½×–2× the input sample count) is preserved so host buffers can be sized once.
- We lose the "any input plugin can be a self-contained player" property; that property is exactly what blocked the missing features upstream.
- Real-time discipline becomes a hard requirement with tests (see `docs/testing/strategy.md`).

## Alternatives considered

- **Mirror the upstream push model** (decoder threads pushing into output plugins) — maximum structural fidelity, but reproduces the gaps (no crossfade outside one plugin, no engine-level gapless, ACM-dependent resampling). Rejected.
- **Pull model with the output callback driving decoding** — puts decode work on the real-time thread; unacceptable for seek, resampling and file IO. Rejected.
- **Hybrid: engine-owned loop with per-codec threads** — equivalent to the decision; the single decode thread per session is simpler and sufficient.
