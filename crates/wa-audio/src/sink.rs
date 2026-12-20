//! Output abstraction: the real-time source interface and the sink trait.

use crate::error::OutputError;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Real-time side of the engine: the interface an output backend pulls audio through.
///
/// Implementations run on the device callback thread and must not allocate, lock, log or
/// block.
pub trait AudioSource: Send {
    /// Number of interleaved channels this source produces.
    fn channels(&self) -> u16;

    /// Fills `out` completely, writing silence wherever no audio is available.
    ///
    /// Returns the number of frames of real audio that were written; the caller must not
    /// assume that a short return means the buffer is incomplete.
    fn fill(&mut self, out: &mut [f32]) -> usize;
}

/// The format an output backend must play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkConfig {
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Number of interleaved channels.
    pub channels: u16,
}

/// An audio output backend.
pub trait OutputSink: Send {
    /// Prepares the device for `config`.
    ///
    /// # Errors
    ///
    /// Returns an error when the device is missing or cannot play the format.
    fn open(&mut self, config: SinkConfig) -> Result<(), OutputError>;

    /// Starts pulling audio from `source` on the device's real-time thread.
    ///
    /// # Errors
    ///
    /// Returns an error when the stream cannot be started.
    fn start(&mut self, source: Box<dyn AudioSource>) -> Result<(), OutputError>;

    /// Stops the stream and releases the device.
    ///
    /// # Errors
    ///
    /// Returns an error when the stream cannot be stopped cleanly.
    fn stop(&mut self) -> Result<(), OutputError>;

    /// Latency between a frame being handed to the backend and being audible, in frames.
    fn latency_frames(&self) -> u64;

    /// Human-readable description of the backend and device.
    fn description(&self) -> String;

    /// Takes any device error observed since the previous call.
    fn take_error(&mut self) -> Option<OutputError>;
}

/// How a [`NullSink`] consumes audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pacing {
    /// A background thread pulls audio at wall-clock speed.
    Realtime,
    /// The owner pulls audio explicitly through a [`NullPump`].
    Manual,
}

#[derive(Default)]
struct NullInner {
    source: Mutex<Option<Box<dyn AudioSource>>>,
    config: Mutex<Option<SinkConfig>>,
    pulled_frames: AtomicU64,
    stop: AtomicBool,
}

impl NullInner {
    fn pump_into(&self, out: &mut [f32]) -> usize {
        let mut guard = self.source.lock().expect("null sink mutex poisoned");
        let Some(source) = guard.as_mut() else {
            out.fill(0.0);
            return 0;
        };

        let produced = source.fill(out);
        self.pulled_frames
            .fetch_add(produced as u64, Ordering::Relaxed);
        produced
    }
}

/// An output backend that plays nothing.
///
/// It exists so that the engine, the player and the command-line front end can be tested
/// and run without an audio device. In [`Pacing::Manual`] mode the owner decides exactly
/// how many frames are consumed, which makes playback tests deterministic.
pub struct NullSink {
    pacing: Pacing,
    inner: Arc<NullInner>,
    thread: Option<JoinHandle<()>>,
}

impl NullSink {
    /// Creates a sink that consumes audio at wall-clock speed.
    pub fn realtime() -> Self {
        Self::new(Pacing::Realtime)
    }

    /// Creates a sink whose consumption is driven through the returned pump.
    pub fn manual() -> (Self, NullPump) {
        let sink = Self::new(Pacing::Manual);
        let pump = NullPump {
            inner: Arc::clone(&sink.inner),
        };
        (sink, pump)
    }

    fn new(pacing: Pacing) -> Self {
        Self {
            pacing,
            inner: Arc::new(NullInner::default()),
            thread: None,
        }
    }

    /// Returns the pacing mode this sink was created with.
    pub const fn pacing(&self) -> Pacing {
        self.pacing
    }
}

impl std::fmt::Debug for NullSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NullSink")
            .field("pacing", &self.pacing)
            .field("pulled_frames", &self.pulled_frames())
            .finish_non_exhaustive()
    }
}

impl NullSink {
    /// Total number of frames pulled from the source so far.
    pub fn pulled_frames(&self) -> u64 {
        self.inner.pulled_frames.load(Ordering::Relaxed)
    }
}

impl OutputSink for NullSink {
    fn open(&mut self, config: SinkConfig) -> Result<(), OutputError> {
        *self.inner.config.lock().expect("null sink mutex poisoned") = Some(config);
        Ok(())
    }

    fn start(&mut self, source: Box<dyn AudioSource>) -> Result<(), OutputError> {
        let config = self
            .inner
            .config
            .lock()
            .expect("null sink mutex poisoned")
            .ok_or_else(|| OutputError::Stream("the sink was not opened".to_owned()))?;

        match self.pacing {
            Pacing::Manual => {
                *self.inner.source.lock().expect("null sink mutex poisoned") = Some(source);
                Ok(())
            }
            Pacing::Realtime => {
                let inner = Arc::clone(&self.inner);
                let chunk_frames = 512_usize;
                let channels = usize::from(config.channels);
                let chunk_duration =
                    Duration::from_secs_f64(chunk_frames as f64 / f64::from(config.sample_rate));

                self.thread = Some(std::thread::spawn(move || {
                    let mut source = source;
                    let mut buffer = vec![0.0_f32; chunk_frames * channels];
                    let mut next = Instant::now();

                    while !inner.stop.load(Ordering::Relaxed) {
                        let produced = source.fill(&mut buffer);
                        inner
                            .pulled_frames
                            .fetch_add(produced as u64, Ordering::Relaxed);

                        next += chunk_duration;
                        let now = Instant::now();
                        if next > now {
                            std::thread::sleep(next - now);
                        } else {
                            next = now;
                        }
                    }
                }));

                Ok(())
            }
        }
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.inner.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        *self.inner.source.lock().expect("null sink mutex poisoned") = None;
        Ok(())
    }

    fn latency_frames(&self) -> u64 {
        0
    }

    fn description(&self) -> String {
        match self.pacing {
            Pacing::Realtime => "null sink (realtime pacing)".to_owned(),
            Pacing::Manual => "null sink (manual pacing)".to_owned(),
        }
    }

    fn take_error(&mut self) -> Option<OutputError> {
        None
    }
}

/// Handle that pulls audio from a manually paced [`NullSink`].
///
/// The handle stays usable after the sink has been handed to the engine, which is what
/// makes deterministic playback tests possible.
pub struct NullPump {
    inner: Arc<NullInner>,
}

impl NullPump {
    /// Pulls audio into `out` and returns how many frames of real audio were produced.
    ///
    /// `out` must hold whole frames.
    pub fn pump_into(&self, out: &mut [f32]) -> usize {
        self.inner.pump_into(out)
    }

    /// Pulls up to `frames` frames and returns how many frames of real audio were produced.
    pub fn pump(&self, frames: usize) -> usize {
        let channels = self
            .inner
            .config
            .lock()
            .expect("null sink mutex poisoned")
            .map_or(0, |config| usize::from(config.channels));
        if channels == 0 {
            return 0;
        }

        let mut buffer = vec![0.0_f32; frames * channels];
        self.pump_into(&mut buffer)
    }

    /// Total number of frames pulled from the source so far.
    pub fn pulled_frames(&self) -> u64 {
        self.inner.pulled_frames.load(Ordering::Relaxed)
    }
}

impl std::fmt::Debug for NullPump {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NullPump")
            .field("pulled_frames", &self.pulled_frames())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{AudioSource, NullSink, OutputSink, Pacing, SinkConfig};
    use std::time::Duration;

    struct Ramp {
        channels: u16,
        next: f32,
    }

    impl AudioSource for Ramp {
        fn channels(&self) -> u16 {
            self.channels
        }

        fn fill(&mut self, out: &mut [f32]) -> usize {
            for sample in out.iter_mut() {
                *sample = self.next;
                self.next += 1.0;
            }
            out.len() / usize::from(self.channels)
        }
    }

    fn open_and_start(sink: &mut NullSink) {
        sink.open(SinkConfig {
            sample_rate: 48_000,
            channels: 2,
        })
        .expect("open");
        sink.start(Box::new(Ramp {
            channels: 2,
            next: 0.0,
        }))
        .expect("start");
    }

    #[test]
    fn manual_pumping_pulls_exact_frame_counts() {
        let (mut sink, pump) = NullSink::manual();
        open_and_start(&mut sink);

        assert_eq!(pump.pump(100), 100);
        assert_eq!(pump.pump(50), 50);
        assert_eq!(pump.pulled_frames(), 150);
        assert_eq!(sink.pacing(), Pacing::Manual);
        assert_eq!(sink.description(), "null sink (manual pacing)");
    }

    #[test]
    fn pumping_into_a_buffer_fills_it() {
        let (mut sink, pump) = NullSink::manual();
        open_and_start(&mut sink);

        let mut buffer = [0.0_f32; 8];
        assert_eq!(pump.pump_into(&mut buffer), 4);
        assert_eq!(buffer, [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    }

    #[test]
    fn pumping_without_a_source_returns_zero() {
        let (_sink, pump) = NullSink::manual();

        let mut buffer = [1.0_f32; 4];
        assert_eq!(pump.pump_into(&mut buffer), 0);
        assert_eq!(buffer, [0.0; 4], "silence must be written");
        assert_eq!(pump.pulled_frames(), 0);
    }

    #[test]
    fn starting_before_opening_is_an_error() {
        let (mut sink, _pump) = NullSink::manual();
        let err = sink
            .start(Box::new(Ramp {
                channels: 2,
                next: 0.0,
            }))
            .expect_err("must fail");
        assert!(err.to_string().contains("not opened"));
    }

    #[test]
    fn realtime_pacing_pulls_audio_and_stops() {
        let mut sink = NullSink::realtime();
        open_and_start(&mut sink);

        std::thread::sleep(Duration::from_millis(60));
        sink.stop().expect("stop");

        assert!(sink.pulled_frames() > 0, "the pacing thread pulled nothing");
        assert_eq!(sink.pacing(), Pacing::Realtime);
    }
}
