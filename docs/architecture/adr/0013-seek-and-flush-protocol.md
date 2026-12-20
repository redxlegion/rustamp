# ADR-0013 — Seek and flush protocol: epoch counter with pre-roll

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Two mechanisms in the engine must stay correct without ever blocking or locking the output
callback:

1. **Flush.** A seek or a source change invalidates audio already queued in the ring
   between the decode thread and the device. Only the consumer (the callback) can drop
   queued samples, and it must not drop audio produced *after* the flush.
2. **Seek accuracy.** Decoders land on packet boundaries, not on the requested frame, and
   lossy decoders need the tail of the preceding packet to reconstruct the first frames
   after a seek. Containers differ: Ogg emits a pre-roll packet that decodes to *no*
   audio, MP3 and AAC restart at a frame boundary, and some containers refuse seeks close
   to the end of the stream.

Measured behaviour while implementing Milestone 2 (fixtures in `fixtures/audio/`):

- Anchoring on the demuxer's reported timestamp was off by one frame at 44.1 kHz when the
  conversion went through floating-point seconds; exact integer arithmetic fixed it.
- Anchoring on the reported timestamp was off by one packet for Ogg Vorbis, because the
  reader lands on a pre-roll packet that produces zero frames.
- Seeking exactly to the last frame failed outright in Ogg ("position out of range").
- Seeking to frame 1 in Ogg produced samples that differed from a continuous decode,
  because the decoder lacked overlap context.

## Decision

**Flush: epoch counter with acknowledgement.**

- `Shared` holds `epoch` and `ack_epoch` atomics. The decode thread bumps `epoch` after
  storing the new position base; the output callback compares `epoch` with the value it
  last saw, and on a change it drains the ring, resets its frame counter, and stores the
  new epoch into `ack_epoch`.
- The decode thread refuses to push audio while `ack_epoch < epoch`. That ordering is what
  makes the drain safe: nothing produced after the flush can be discarded.
- The callback never waits, never locks and never allocates; the decode thread waits by
  polling, which is fine because it is not real-time. If the device is stopped the
  callback simply does not run, and production pauses until it does — commands keep being
  processed.

**Seek: pre-roll backoff, then decode forward to the exact frame.**

- A seek is attempted at `frame - SEEK_PREROLL_FRAMES` (4096 frames). If the reader refuses
  the seek or lands past the target, the backoff doubles and the seek is retried; one
  attempt always remains at the requested position itself.
- The anchor is taken from the first packet that actually produces frames — not from the
  timestamp the reader reports — and is converted to frames with exact integer arithmetic
  (`ticks * numer * rate / denom`).
- The engine then decodes and discards until the frame counter reaches the requested frame,
  which both lands exactly and gives lossy decoders their overlap context.
- The resampler's warm-up delay is subtracted from the reported position, and the position
  clock is scaled from the output rate back to the source rate.

## Consequences

- Seeks land exactly on the requested frame for WAV, FLAC, Ogg Vorbis, MP3 and AAC, and
  seeking to the last frame works everywhere.
- A seek decodes up to ~4096 extra frames (≈93 ms at 44.1 kHz) — negligible for
  user-initiated seeks, and it makes the behaviour identical across containers.
- The position clock is a display value: reading it while a seek is in flight can briefly
  mix the old base with the new counter. This is documented on `Engine::position_frames`.
- The flush handshake means the decode thread can stall behind a stopped device. That is
  intended: producing audio nobody consumes would only fill the ring with stale samples.

## Alternatives considered

- **Timeout-based flush** (wait N ms, then push anyway) — can discard freshly produced
  audio when a device callback is slow. Rejected.
- **Clearing the ring from the producer side** — impossible with a single-consumer ring;
  swapping rings per seek would need cross-thread ownership transfer on the callback.
  Rejected.
- **Trusting the demuxer's seek result** — measured to be off by a frame (float rounding)
  and by a packet (pre-roll). Rejected.
- **Seeking without pre-roll** — simpler, but leaves audible artifacts after seeks in
  Vorbis and fails near the end of Ogg streams. Rejected.
