# ADR-0012 — Resampling, DSP chain and analysis taps

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Upstream resamples with Windows ACM (`Src/Winamp/Resampler.h`, `HACMSTREAM`, wrapped by `ResamplingReader` with a 1024-byte buffer) — Windows-only and quality-bounded by the OS codec. DSP plugins are chained through `In_Module::dsp_dosamples(short* samples, numsamples, bps, nch, srate)` and may return between ½× and 2× the input sample count (`Src/Winamp/DSP.H`). The 10-band EQ is driven by `EQSet(on, char data[10], preamp)` with a 0–64 slider range where 31 = 0 dB, 0 = +12 dB, 63 = −12 dB (`Src/Winamp/IN2.H`, `Eq.cpp`, `eq10dsp.h`). Visualisation data is delivered as `spectrumData[2][576]` / `waveformData[2][576]` (`Src/Winamp/VIS.H`) from a 512-sample FFT window (`SABuffer.h`).

## Decision

- **Resampling:** `rubato` 5 in `wa-audio`, driven with preallocated input/output buffers and a fixed ratio per session; ratio changes (device switch, speed change) rebuild the resampler off the real-time path. Sinc resampler for quality, FFT resampler when CPU headroom matters.
- **DSP contract:** `DspStage::process(&mut AudioBuffer, max_out_frames) -> usize`, host-owned buffers, preserving the ½×–2× growth bound so buffers are sized once. The chain runs on the decode thread (not the device callback).
- **EQ:** biquad bank reproducing upstream band centres, Q and gain mapping from `eq10dsp.h`; slider mapping 0–64 (31 = 0 dB) preserved exactly so imported settings and muscle memory carry over. Preamp included.
- **Replay gain:** scan (EBU R128-style) in `wa-dsp`; application as an engine gain stage using tag values or scan results; preamp from config.
- **Analysis taps:** a tap on the decode thread computes spectrum/waveform with `realfft` and publishes the classic `[2][576]` contract for visualisations and plugins; VU/peak meters come from the same tap.
- **Time-stretch (M7):** WSOLA implemented in `wa-dsp`, bounded speed range, optional.
- **No-allocation proof:** an `assert_no_alloc`-based test exercises the decode loop and the sink callback in steady state.

## Consequences

- Sample-rate conversion becomes cross-platform, deterministic and testable (exact output lengths, no NaN, DC preservation).
- The classic EQ and visualisation contracts are preserved, which keeps plugin and skin compatibility feasible.
- DSP runs on the decode thread: a misbehaving stage can cause underruns but cannot corrupt the device callback.
- WSOLA quality at extreme speeds is a known risk (see assessment §7).

## Alternatives considered

- **`samplerate` (libsamplerate FFI)** — excellent quality, but a C dependency and `unsafe` surface. Rejected.
- **Hand-rolled polyphase resampler** — full control, but unnecessary risk and maintenance for a solved problem. Rejected.
- **Run DSP on the device callback** — lowest latency, but any stage fault causes audible glitches and violates the "no work on the RT thread" rule. Rejected.
- **Match upstream's `short`-sample DSP ABI internally** — we keep `f32` internally and convert only at plugin boundaries (plugins receive the classic 16-bit layout).
