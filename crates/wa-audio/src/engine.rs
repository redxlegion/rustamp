//! The audio engine: decode thread, control and event channels, and the real-time source.
//!
//! The engine keeps one output stream open for its whole lifetime. Sources are swapped by
//! command, so the device is never restarted between tracks; gapless playback builds on the
//! same mechanism ([ADR-0003](../../../docs/architecture/adr/0003-audio-pipeline-ownership.md)).

use crate::dsp::{ChannelMix, Gain};
use crate::error::AudioError;
use crate::ring::{RingConsumer, RingProducer, audio_ring};
use crate::session::Session;
use crate::sink::{AudioSource, OutputSink, SinkConfig};
use crate::tap::VisualizationTap;
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;
use wa_codec::Decoder;
use wa_core::{AudioProcessor, Pan, StreamFormat, Volume};

/// Frames produced per decode iteration.
const DECODE_CHUNK_FRAMES: usize = 1_024;

/// How long the decode thread sleeps when it has nothing to do.
const IDLE_SLEEP: Duration = Duration::from_micros(500);

/// Seconds of frames the visualisation tap can hold before it starts dropping.
const VISUALIZATION_SECONDS: usize = 4;

/// Commands accepted by the decode thread.
pub enum EngineCommand {
    /// Replaces the current source and starts it at `start_frame`.
    Open {
        /// Decoder for the new source.
        decoder: Box<dyn Decoder>,
        /// Frame to start from.
        start_frame: u64,
        /// Playback speed, 0.5×–2.0×.
        speed: f32,
    },
    /// Starts fading from the current source into a new one.
    OpenNext {
        /// Decoder for the incoming source.
        decoder: Box<dyn Decoder>,
        /// Frame to start the incoming source from.
        start_frame: u64,
    },
    /// Seeks the current source.
    Seek {
        /// Target frame.
        frame: u64,
    },
    /// Installs or removes the audio processor.
    SetProcessor {
        /// The processor, or `None` to remove it.
        processor: Option<Box<dyn AudioProcessor>>,
    },
    /// Stops producing audio; the output stream stays open.
    Stop,
    /// Ends the decode thread and releases the device.
    Shutdown,
}

impl std::fmt::Debug for EngineCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open { start_frame, .. } => f
                .debug_struct("Open")
                .field("start_frame", start_frame)
                .finish_non_exhaustive(),
            Self::OpenNext { .. } => f.write_str("OpenNext"),
            Self::Seek { frame } => f.debug_struct("Seek").field("frame", frame).finish(),
            Self::SetProcessor { .. } => f.write_str("SetProcessor"),
            Self::Stop => f.write_str("Stop"),
            Self::Shutdown => f.write_str("Shutdown"),
        }
    }
}

/// Events published by the decode thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    /// The current source reached its end.
    SourceEnded,
    /// A crossfade promoted the incoming source to the current one.
    SourceChanged,
    /// The output device recovered after a failure.
    DeviceRecovered {
        /// Human-readable reason for the failure that was recovered from.
        reason: String,
    },
    /// The output device ran out of audio.
    Underrun {
        /// Frames of silence that were inserted.
        frames: u64,
    },
    /// The output device reported a failure.
    DeviceLost {
        /// Human-readable reason.
        reason: String,
    },
    /// The engine could not continue with the current source.
    Error {
        /// Human-readable description.
        message: String,
    },
}

/// Engine configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineConfig {
    /// Format the output device plays.
    pub output: StreamFormat,
    /// Capacity of the ring between the decode thread and the device, in frames.
    pub ring_frames: usize,
    /// Frames that must be queued before playback starts, in frames.
    pub prebuffer_frames: usize,
    /// Crossfade window in frames; `0` disables crossfading.
    pub fade_frames: usize,
}

impl EngineConfig {
    /// Creates a configuration with defaults suited to interactive playback.
    pub fn new(output: StreamFormat) -> Self {
        Self {
            output,
            ring_frames: 16_384,
            prebuffer_frames: 1_024,
            fade_frames: 0,
        }
    }
}

/// State shared between the decode thread, the output callback and the engine handle.
///
/// Everything here is a single atomic: the real-time side never takes a lock.
#[derive(Debug)]
struct Shared {
    paused: AtomicBool,
    ready: AtomicBool,
    active: AtomicBool,
    epoch: AtomicU64,
    ack_epoch: AtomicU64,
    base_frames: AtomicU64,
    frames_since_epoch: AtomicU64,
    delay_frames: AtomicU64,
    position_scale_bits: AtomicU64,
    underrun_frames: AtomicU64,
    volume_bits: AtomicU32,
    pan_bits: AtomicU32,
}

impl Shared {
    fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            active: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
            ack_epoch: AtomicU64::new(0),
            base_frames: AtomicU64::new(0),
            frames_since_epoch: AtomicU64::new(0),
            delay_frames: AtomicU64::new(0),
            position_scale_bits: AtomicU64::new(1.0_f64.to_bits()),
            underrun_frames: AtomicU64::new(0),
            volume_bits: AtomicU32::new(Volume::UNITY.get().to_bits()),
            pan_bits: AtomicU32::new(Pan::CENTER.get().to_bits()),
        }
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    fn pan(&self) -> f32 {
        f32::from_bits(self.pan_bits.load(Ordering::Relaxed))
    }

    /// The source-frame position of the audio the device has consumed.
    ///
    /// The resampler delay is removed, the consumed output frames are
    /// scaled back to the source rate, and the position the current
    /// source started from is added.
    pub(crate) fn position_frames(&self) -> u64 {
        let base = self.base_frames.load(Ordering::Acquire);
        let played = self.frames_since_epoch.load(Ordering::Acquire);
        let delay = self.delay_frames.load(Ordering::Relaxed);
        let scale = f64::from_bits(self.position_scale_bits.load(Ordering::Relaxed));

        // Both operands are non-negative and bounded by the stream length.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let advanced = (played.saturating_sub(delay) as f64 * scale) as u64;

        base.saturating_add(advanced)
    }

    /// Invalidates queued audio and rebases the position clock.
    ///
    /// The decode thread must not push audio until the output callback has acknowledged the
    /// new epoch, which it does after draining the ring.
    fn flush(&self, base_frames: u64) {
        self.base_frames.store(base_frames, Ordering::Release);
        self.ready.store(false, Ordering::Release);
        // The queued audio is invalidated, so the frames the device
        // consumed for it no longer count towards the position.
        self.frames_since_epoch.store(0, Ordering::Release);
        self.epoch.fetch_add(1, Ordering::AcqRel);
    }
}

/// Handle to a running audio engine.
#[derive(Debug)]
pub struct Engine {
    shared: Arc<Shared>,
    control: Sender<EngineCommand>,
    events: Receiver<EngineEvent>,
    thread: Option<JoinHandle<()>>,
    output: StreamFormat,
    description: String,
    latency_frames: u64,
    visualization: Option<VisualizationTap>,
    tap_channels: Arc<AtomicU16>,
}

impl Engine {
    /// Starts an engine that plays through `sink`.
    ///
    /// # Errors
    ///
    /// Returns an error when the device cannot be opened or the decode thread cannot start.
    pub fn start(mut sink: Box<dyn OutputSink>, config: EngineConfig) -> Result<Self, AudioError> {
        let channels = config.output.channels();
        sink.open(SinkConfig {
            sample_rate: config.output.sample_rate(),
            channels,
        })?;

        let description = sink.description();
        let latency_frames = sink.latency_frames();
        let tap_capacity = usize::try_from(config.output.sample_rate()).unwrap_or(48_000)
            * VISUALIZATION_SECONDS
            * usize::from(channels);
        let (tap_producer, tap_consumer) = rtrb::RingBuffer::<f32>::new(tap_capacity);
        let tap_channels = Arc::new(AtomicU16::new(2));
        let shared = Arc::new(Shared::new());
        let (control, control_rx) = bounded::<EngineCommand>(64);
        let (event_tx, events) = bounded::<EngineEvent>(256);

        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("wa-audio-decode".to_owned())
            .spawn(move || {
                decode_loop(DecodeThreadInit {
                    sink,
                    tap: tap_producer,
                    shared: thread_shared,
                    control: control_rx,
                    events: event_tx,
                    config,
                });
            })
            .map_err(|err| AudioError::Config(format!("cannot start the decode thread: {err}")))?;

        Ok(Self {
            shared,
            control,
            events,
            thread: Some(thread),
            output: config.output,
            description,
            latency_frames,
            visualization: Some(VisualizationTap::new(
                tap_consumer,
                Arc::clone(&tap_channels),
            )),
            tap_channels,
        })
    }

    /// Format the engine plays.
    pub const fn output_format(&self) -> StreamFormat {
        self.output
    }

    /// Description of the output backend and device.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Latency reported by the output backend, in frames.
    pub const fn latency_frames(&self) -> u64 {
        self.latency_frames
    }

    /// Warm-up delay of the resampler for the current source, in output frames.
    ///
    /// Zero when the source rate already matches the output rate.
    pub fn output_delay_frames(&self) -> u64 {
        self.shared.delay_frames.load(Ordering::Relaxed)
    }

    /// Receiver for engine events.
    pub fn events(&self) -> &Receiver<EngineEvent> {
        &self.events
    }

    /// Replaces the current source.
    ///
    /// # Errors
    ///
    /// Returns an error when the decoder's channel count cannot be converted, or when the
    /// engine has stopped.
    pub fn open(
        &self,
        decoder: Box<dyn Decoder>,
        start_frame: u64,
        speed: f32,
    ) -> Result<(), AudioError> {
        if !(0.5..=2.0).contains(&speed) {
            return Err(AudioError::Speed { speed });
        }
        ChannelMix::new(decoder.format().channels(), self.output.channels())?;
        // The tap publishes output-format samples, so its channel count follows
        // the output stream, not the source.
        self.tap_channels
            .store(self.output.channels(), Ordering::Relaxed);
        self.send(EngineCommand::Open {
            decoder,
            start_frame,
            speed,
        })
    }

    /// Starts fading from the current source into a new one.
    ///
    /// The incoming source plays at the current session's speed. When
    /// crossfading is disabled, the incoming source replaces the current
    /// one. When the incoming source has no known length or is shorter than
    /// the fade window, the current source plays out.
    ///
    /// # Errors
    ///
    /// Returns an error when the engine has stopped.
    pub fn open_next(&self, decoder: Box<dyn Decoder>, start_frame: u64) -> Result<(), AudioError> {
        self.send(EngineCommand::OpenNext {
            decoder,
            start_frame,
        })
    }

    /// Seeks the current source to `frame`.
    ///
    /// # Errors
    ///
    /// Returns an error when the engine has stopped.
    pub fn seek(&self, frame: u64) -> Result<(), AudioError> {
        self.send(EngineCommand::Seek { frame })
    }

    /// Installs or removes the audio processor.
    ///
    /// The processor runs on the decode thread, after resampling, channel mixing and
    /// gain. Replacing it does not interrupt playback; filter state is cleared when a
    /// source is opened or seeked.
    ///
    /// # Errors
    ///
    /// Returns an error when the engine has stopped.
    pub fn set_processor(
        &self,
        processor: Option<Box<dyn AudioProcessor>>,
    ) -> Result<(), AudioError> {
        self.send(EngineCommand::SetProcessor { processor })
    }

    /// Takes the visualisation tap.
    ///
    /// The tap can only be taken once; later calls return `None`.
    pub fn visualization_consumer(&mut self) -> Option<VisualizationTap> {
        self.visualization.take()
    }

    /// Stops producing audio while keeping the output stream open.
    ///
    /// # Errors
    ///
    /// Returns an error when the engine has stopped.
    pub fn stop(&self) -> Result<(), AudioError> {
        self.send(EngineCommand::Stop)
    }

    /// Pauses or resumes playback.
    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Release);
    }

    /// Returns `true` while playback is paused.
    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::Acquire)
    }

    /// Sets the output volume.
    pub fn set_volume(&self, volume: Volume) {
        self.shared
            .volume_bits
            .store(volume.get().to_bits(), Ordering::Relaxed);
    }

    /// Sets the stereo balance.
    pub fn set_pan(&self, pan: Pan) {
        self.shared
            .pan_bits
            .store(pan.get().to_bits(), Ordering::Relaxed);
    }

    /// Current playback position in frames of the source.
    ///
    /// The value is derived from the frames the device actually consumed: the resampler
    /// delay is removed, the count is scaled from the output rate back to the source rate,
    /// and the position the current source started from is added. Reading it while a seek
    /// is in flight can briefly mix the old base with the new counter, which is why callers
    /// treat it as a display value rather than an exact index.
    pub fn position_frames(&self) -> u64 {
        self.shared.position_frames()
    }

    /// Stops the engine and releases the device.
    ///
    /// # Errors
    ///
    /// Returns an error when the decode thread could not be joined.
    pub fn shutdown(mut self) -> Result<(), AudioError> {
        self.stop_thread()
    }

    fn send(&self, command: EngineCommand) -> Result<(), AudioError> {
        self.control.send(command).map_err(|_| AudioError::Stopped)
    }

    fn stop_thread(&mut self) -> Result<(), AudioError> {
        let _ = self.control.send(EngineCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| AudioError::Config("the decode thread panicked".to_owned()))?;
        }
        Ok(())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.stop_thread();
    }
}

/// The real-time side of the engine: reads the ring on the device callback thread.
struct RingSource {
    consumer: RingConsumer,
    shared: Arc<Shared>,
    channels: u16,
    seen_epoch: u64,
}

impl AudioSource for RingSource {
    fn channels(&self) -> u16 {
        self.channels
    }

    fn fill(&mut self, out: &mut [f32]) -> usize {
        let channels = usize::from(self.channels);

        let epoch = self.shared.epoch.load(Ordering::Acquire);
        if epoch != self.seen_epoch {
            // A seek or a source change invalidated everything that is queued.
            self.consumer.discard();
            self.seen_epoch = epoch;
            self.shared.frames_since_epoch.store(0, Ordering::Release);
            self.shared.ack_epoch.store(epoch, Ordering::Release);
        }

        if self.shared.paused.load(Ordering::Acquire) || !self.shared.ready.load(Ordering::Acquire)
        {
            out.fill(0.0);
            return 0;
        }

        let popped = self.consumer.pop(out);
        out[popped..].fill(0.0);

        let frames = popped / channels;
        if frames > 0 {
            self.shared
                .frames_since_epoch
                .fetch_add(frames as u64, Ordering::Release);
        }

        if popped < out.len() && self.shared.active.load(Ordering::Acquire) {
            self.shared
                .underrun_frames
                .fetch_add(((out.len() - popped) / channels) as u64, Ordering::Relaxed);
        }

        frames
    }
}

/// Sleeps briefly when the decode thread has nothing to do.
fn idle() {
    std::thread::sleep(IDLE_SLEEP);
}

/// Publishes the processed interleaved samples to the visualisation tap.
///
/// A full tap drops samples: the visualisation is a hint, not a data path.
fn publish_interleaved(tap: &mut rtrb::Producer<f32>, samples: &[f32]) {
    for sample in samples {
        let _ = tap.push(*sample);
    }
}

/// State owned by the decode thread.
struct DecodeThread {
    sink: Box<dyn OutputSink>,
    /// Producer end of the current ring; `None` while the sink is stopped.
    producer: Option<RingProducer>,
    tap: rtrb::Producer<f32>,
    shared: Arc<Shared>,
    control: Receiver<EngineCommand>,
    events: Sender<EngineEvent>,
    config: EngineConfig,
    session: Option<Session>,
    /// Incoming session of an in-progress crossfade.
    next_session: Option<Session>,
    /// Frames already mixed during the current crossfade.
    fade_progress: usize,
    /// Source frames the incoming session started at.
    next_start_frame: u64,
    /// Source frames per output frame of the incoming session.
    next_scale: f64,
    /// Warm-up delay of the incoming session, in output frames.
    next_delay: u64,
    /// Output frames the crossfade mixed.
    fade_mixed_frames: u64,
    /// Output frames of the incoming track the device has heard.
    fade_in_heard: u64,
    /// Output frames the device had consumed when the last rebase happened.
    fade_consumed_base: u64,
    /// Speed of the current session, reused when opening the next one.
    speed: f32,
    processor: Option<Box<dyn AudioProcessor>>,
    chunk: Vec<f32>,
    /// Scratch for the incoming session during a crossfade.
    next_chunk: Vec<f32>,
    reported_underruns: u64,
}

impl DecodeThread {
    fn emit(&self, event: EngineEvent) {
        let _ = self.events.try_send(event);
    }

    fn channels(&self) -> usize {
        usize::from(self.config.output.channels())
    }

    /// Applies one command; returns `false` when the thread must stop.
    fn handle_command(&mut self, command: EngineCommand) -> bool {
        match command {
            EngineCommand::Open {
                decoder,
                start_frame,
                speed,
            } => self.open(decoder, start_frame, speed),
            EngineCommand::OpenNext {
                decoder,
                start_frame,
            } => self.open_next(decoder, start_frame),
            EngineCommand::Seek { frame } => self.seek(frame),
            EngineCommand::SetProcessor { processor } => self.processor = processor,
            EngineCommand::Stop => {
                self.session = None;
                self.next_session = None;
                self.fade_progress = 0;
                self.reset_fade_state();
                self.shared.active.store(false, Ordering::Release);
                self.shared.flush(0);
            }
            EngineCommand::Shutdown => return false,
        }
        true
    }

    fn open(&mut self, decoder: Box<dyn Decoder>, start_frame: u64, speed: f32) {
        if let Some(processor) = self.processor.as_mut() {
            processor.reset();
        }

        match Session::new(decoder, self.config.output, start_frame, speed) {
            Ok(session) => {
                self.speed = speed;
                self.next_session = None;
                self.fade_progress = 0;
                self.reset_fade_state();
                let scale = f64::from(session.source_format().sample_rate())
                    / f64::from(self.config.output.sample_rate())
                    * f64::from(speed);
                self.shared
                    .position_scale_bits
                    .store(scale.to_bits(), Ordering::Relaxed);
                self.shared
                    .delay_frames
                    .store(session.delay_frames(), Ordering::Relaxed);
                self.shared.active.store(true, Ordering::Release);
                self.shared.flush(start_frame);
                self.session = Some(session);
            }
            Err(err) => {
                self.emit(EngineEvent::Error {
                    message: err.to_string(),
                });
                self.shared.active.store(false, Ordering::Release);
                self.shared.flush(0);
                self.session = None;
            }
        }
    }

    fn seek(&mut self, frame: u64) {
        let Some(session) = self.session.as_mut() else {
            return;
        };

        if let Some(processor) = self.processor.as_mut() {
            processor.reset();
        }

        match session.seek(frame) {
            Ok(position) => {
                // A seek cancels an in-progress crossfade.
                self.next_session = None;
                self.fade_progress = 0;
                self.reset_fade_state();
                self.shared.flush(position);
            }
            Err(err) => {
                self.emit(EngineEvent::Error {
                    message: err.to_string(),
                });
                self.shared.active.store(false, Ordering::Release);
                self.shared.flush(0);
                self.session = None;
                self.next_session = None;
                self.fade_progress = 0;
                self.reset_fade_state();
            }
        }
    }

    /// Stores a new session for a crossfade into it.
    fn open_next(&mut self, decoder: Box<dyn Decoder>, start_frame: u64) {
        if self.config.fade_frames == 0 || self.session.is_none() {
            // No fade configured, or nothing to fade from: replace the
            // current session.
            self.open(decoder, start_frame, self.speed);
            return;
        }

        // A fade only starts when the next track's length is known and at
        // least the fade window; otherwise the current track plays out.
        // The fade window counts output frames, so the length of the track
        // is compared in the output domain too.
        let format = decoder.format();
        let frames = format.frames();
        let Some(frames) = frames else {
            return;
        };
        let output_rate = u128::from(self.config.output.sample_rate());
        let source_rate = u128::from(format.sample_rate());
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let length = (u128::from(frames) * output_rate / source_rate) as u64;
        if length < self.config.fade_frames as u64 {
            return;
        }

        match Session::new(decoder, self.config.output, start_frame, self.speed) {
            Ok(next) => {
                let scale = f64::from(next.source_format().sample_rate())
                    / f64::from(self.config.output.sample_rate())
                    * f64::from(self.speed);
                let delay = next.delay_frames();
                self.next_session = Some(next);
                self.fade_progress = 0;
                self.next_start_frame = start_frame;
                self.next_scale = scale;
                self.next_delay = delay;
                self.fade_mixed_frames = 0;
                self.fade_in_heard = 0;
                // The base of the consumed frames is captured when the fade
                // starts mixing; until then the fade has mixed no frame, so
                // the incoming track has heard none either.
            }
            Err(err) => {
                self.emit(EngineEvent::Error {
                    message: err.to_string(),
                });
                // The current track plays out.
            }
        }
    }

    /// Turns device errors and underrun counters into events.
    ///
    /// A device error triggers recovery: the sink is restarted with
    /// exponential backoff and the current session is resynchronised.
    fn poll_device(&mut self) {
        if let Some(err) = self.sink.take_error() {
            let reason = err.to_string();
            self.emit(EngineEvent::DeviceLost {
                reason: reason.clone(),
            });
            self.recover_device(reason);
        }

        let underruns = self.shared.underrun_frames.load(Ordering::Relaxed);
        if underruns > self.reported_underruns {
            self.emit(EngineEvent::Underrun {
                frames: underruns - self.reported_underruns,
            });
            self.reported_underruns = underruns;
        }
    }

    /// Attempts to restart the sink after a device failure.
    ///
    /// Restarts are retried with a backoff of 100 ms doubling to 2 s, at
    /// most five attempts. On success the current session is resynchronised
    /// at the output-frame position mapped back through `position_scale`
    /// and the ring is flushed; on exhaustion playback stops.
    fn recover_device(&mut self, reason: String) {
        // The position is captured before the sink is restarted: the fresh
        // callback resets the frame counter of the epoch it sees.
        let position = self.shared.position_frames();
        let _ = self.sink.stop();
        self.producer = None;

        for attempt in 0..5 {
            let backoff = Duration::from_millis(100_u64 << attempt).min(Duration::from_secs(2));
            std::thread::sleep(backoff);
            if self.start_sink().is_ok() {
                let reason = match self.resync_sessions(position) {
                    Some(note) => format!("{reason}; {note}"),
                    None => reason,
                };
                self.emit(EngineEvent::DeviceRecovered { reason });
                return;
            }
        }

        self.emit(EngineEvent::Error {
            message: format!("the audio device failed after 5 recovery attempts: {reason}"),
        });
        self.session = None;
        self.next_session = None;
        self.fade_progress = 0;
        self.shared.active.store(false, Ordering::Release);
    }

    /// Re-opens the current session at `position`, the source-frame position
    /// the device had consumed, and flushes the ring.
    ///
    /// A crossfade in flight survives: the incoming session resumes at the
    /// position the device heard of it, so the track is neither dropped nor
    /// played twice.
    ///
    /// Returns a note when a session could not be resynchronised.
    fn resync_sessions(&mut self, position: u64) -> Option<String> {
        let heard = self.heard_incoming_frames();
        self.fade_in_heard = heard;
        let next_position = self.next_source_position(heard);

        let mut base = position;
        let mut failures = Vec::new();
        if let Some(session) = self.session.as_mut() {
            // A source that cannot be seeked (a live stream) keeps playing
            // from where it is; the audio the device lost is lost either way.
            match session.seek(position) {
                Ok(seeked) => base = seeked,
                Err(err) => failures.push(format!(
                    "the current track could not be resynchronised: {err}"
                )),
            }
        }
        // The incoming session that cannot be seeked keeps playing from where
        // it is. That position is never behind the frames the device heard,
        // so the track is not played twice, but the frames the device missed
        // are gone: the recovery reports it.
        if let Some(next) = self.next_session.as_mut()
            && let Err(err) = next.seek(next_position)
        {
            failures.push(format!(
                "the incoming track could not be resynchronised: {err}"
            ));
        }
        self.shared.flush(base);
        // The flush rebases the frame counter of the device, so the frames
        // heard from here on are counted from zero again.
        self.fade_consumed_base = 0;
        (!failures.is_empty()).then(|| failures.join("; "))
    }

    /// Source frames of the incoming session that follow `heard` output frames.
    ///
    /// The warm-up delay of the resampler is not audible audio, so it does not
    /// count towards the position, exactly as in [`Shared::position_frames`].
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn next_source_position(&self, heard: u64) -> u64 {
        let advanced = heard.saturating_sub(self.next_delay);
        self.next_start_frame + (advanced as f64 * self.next_scale) as u64
    }

    /// Output frames of the incoming session the device heard during the fade.
    ///
    /// The frames heard before an earlier recovery count as well: the
    /// incoming track resumes where the device left it, however often the
    /// device died.
    fn heard_incoming_frames(&self) -> u64 {
        let consumed = self
            .shared
            .frames_since_epoch
            .load(Ordering::Acquire)
            .saturating_sub(self.fade_consumed_base);
        let room = self.fade_mixed_frames.saturating_sub(self.fade_in_heard);
        self.fade_in_heard + consumed.min(room)
    }

    /// Forgets the state of a crossfade that is not running.
    fn reset_fade_state(&mut self) {
        self.next_start_frame = 0;
        self.next_scale = 1.0;
        self.next_delay = 0;
        self.fade_mixed_frames = 0;
        self.fade_in_heard = 0;
        self.fade_consumed_base = 0;
    }

    /// Produces one chunk of audio when the ring has room and playback is active.
    fn produce(&mut self) {
        // Never push audio that a pending flush would discard.
        if self.shared.ack_epoch.load(Ordering::Acquire) < self.shared.epoch.load(Ordering::Acquire)
        {
            idle();
            return;
        }

        let channels = self.channels();
        let free = self.producer.as_ref().map_or(0, RingProducer::available);

        let Some(session) = self.session.as_mut() else {
            idle();
            return;
        };

        if self.shared.paused.load(Ordering::Relaxed) {
            // Pause cancels an in-progress crossfade.
            self.next_session = None;
            self.fade_progress = 0;
            idle();
            return;
        }
        if free < channels {
            idle();
            return;
        }

        if !self.shared.ready.load(Ordering::Relaxed) {
            let queued = self.producer.as_ref().map_or(0, RingProducer::capacity) - free;
            let prebuffer = self.config.prebuffer_frames * channels;
            if queued >= prebuffer || session.is_finished() {
                self.shared.ready.store(true, Ordering::Release);
            }
        }

        let frames = (free / channels).min(DECODE_CHUNK_FRAMES);
        let gain = Gain::new(self.shared.volume(), self.shared.pan());

        if self.next_session.is_some() {
            self.produce_fade(frames, channels, gain);
            return;
        }

        match session.produce(&mut self.chunk[..frames * channels], gain) {
            Ok(0) => {
                self.emit(EngineEvent::SourceEnded);
                self.shared.active.store(false, Ordering::Release);
                self.session = None;
            }
            Ok(written) => self.push_output(written, channels),
            Err(err) => {
                self.emit(EngineEvent::Error {
                    message: err.to_string(),
                });
                self.shared.active.store(false, Ordering::Release);
                self.shared.flush(0);
                self.session = None;
            }
        }
    }

    /// Runs the processor, visualisation tap and ring on `written` frames of
    /// `self.chunk`.
    fn push_output(&mut self, written: usize, channels: usize) {
        let output = self.config.output;
        let samples = &mut self.chunk[..written * channels];
        if let Some(processor) = self.processor.as_mut() {
            processor.process(samples, output);
        }
        publish_interleaved(&mut self.tap, samples);
        if let Some(producer) = self.producer.as_mut() {
            producer.push(samples);
        }
    }

    /// Makes the incoming session the current one and ends the crossfade.
    fn promote_next(&mut self) {
        if self.next_session.is_some() {
            self.session = self.next_session.take();
            self.fade_progress = 0;
            self.emit(EngineEvent::SourceChanged);
        }
    }

    /// Produces one chunk from both sessions and mixes it with equal-power
    /// ramps over the fade window.
    fn produce_fade(&mut self, frames: usize, channels: usize, gain: Gain) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(next) = self.next_session.as_mut() else {
            return;
        };
        let outgoing = session.produce(&mut self.chunk[..frames * channels], gain);
        let incoming = next.produce(&mut self.next_chunk[..frames * channels], gain);
        match (outgoing, incoming) {
            (Ok(out_written), Ok(in_written)) => {
                if out_written == 0 || in_written == 0 {
                    // One side is exhausted: promote the incoming session
                    // and push the remaining audio unmixed.
                    self.promote_next();
                    if out_written == 0 && in_written == 0 {
                        self.emit(EngineEvent::SourceEnded);
                        self.shared.active.store(false, Ordering::Release);
                        self.session = None;
                        return;
                    }
                    if out_written == 0 {
                        self.chunk[..in_written * channels]
                            .copy_from_slice(&self.next_chunk[..in_written * channels]);
                        self.push_output(in_written, channels);
                    } else {
                        self.push_output(out_written, channels);
                    }
                    return;
                }
                let mixed = out_written.min(in_written);
                let fade_frames = self.config.fade_frames;
                for frame in 0..mixed {
                    let t = (self.fade_progress + frame) as f32 / fade_frames as f32;
                    let out_gain = (std::f32::consts::FRAC_PI_2 * t).cos();
                    let in_gain = (std::f32::consts::FRAC_PI_2 * t).sin();
                    for channel in 0..channels {
                        let index = frame * channels + channel;
                        self.chunk[index] =
                            self.chunk[index] * out_gain + self.next_chunk[index] * in_gain;
                    }
                }
                if self.fade_mixed_frames == 0 {
                    // The fade starts here: the frames the device consumed
                    // so far belong to the outgoing track. The frames that
                    // were still queued when the fade started are counted
                    // with the fade, which costs at most the length of the
                    // ring.
                    self.fade_consumed_base =
                        self.shared.frames_since_epoch.load(Ordering::Acquire);
                }
                self.fade_progress += mixed;
                self.fade_mixed_frames += mixed as u64;

                if in_written > mixed {
                    // The outgoing track ended: the incoming continues alone.
                    // Its gain ramps from the value the fade had reached up
                    // to full level, so the hand-over does not step.
                    let start = (std::f32::consts::FRAC_PI_2
                        * (self.fade_progress as f32 / fade_frames as f32))
                        .sin();
                    let count = (in_written - mixed) as f32;
                    for frame in mixed..in_written {
                        let step = (frame - mixed + 1) as f32 / count;
                        let gain = start + (1.0 - start) * step;
                        for channel in 0..channels {
                            let index = frame * channels + channel;
                            self.chunk[index] = self.next_chunk[index] * gain;
                        }
                    }
                    self.promote_next();
                    self.push_output(in_written, channels);
                    return;
                }
                if out_written > mixed {
                    // The incoming track ended early: the outgoing fades out
                    // alone and plays out. Its gain ramps down to silence, so
                    // the track does not stop at a reduced level.
                    let start = (std::f32::consts::FRAC_PI_2
                        * (self.fade_progress as f32 / fade_frames as f32))
                        .cos();
                    let count = (out_written - mixed) as f32;
                    for frame in mixed..out_written {
                        let step = (frame - mixed + 1) as f32 / count;
                        let gain = start * (1.0 - step);
                        for channel in 0..channels {
                            let index = frame * channels + channel;
                            self.chunk[index] *= gain;
                        }
                    }
                    self.next_session = None;
                    self.fade_progress = 0;
                    self.push_output(out_written, channels);
                    return;
                }

                if self.fade_progress >= fade_frames {
                    self.promote_next();
                }
                self.push_output(mixed, channels);
            }
            (Err(err), _) | (_, Err(err)) => {
                self.emit(EngineEvent::Error {
                    message: err.to_string(),
                });
                self.shared.active.store(false, Ordering::Release);
                self.shared.flush(0);
                self.session = None;
                self.next_session = None;
                self.fade_progress = 0;
            }
        }
    }

    /// Creates a fresh ring and starts the sink on it.
    ///
    /// The previous ring (if any) is dropped with the old source, which
    /// disconnects the old producer; a successful restart installs a new
    /// one.
    fn start_sink(&mut self) -> Result<(), AudioError> {
        let channels = usize::from(self.config.output.channels());
        let (producer, consumer) = audio_ring(self.config.ring_frames * channels);
        let source = RingSource {
            consumer,
            shared: Arc::clone(&self.shared),
            channels: self.config.output.channels(),
            // The fresh ring starts in the current epoch, so its first fill
            // does not reset the frame counter.
            seen_epoch: self.shared.epoch.load(Ordering::Acquire),
        };
        self.sink
            .start(Box::new(source))
            .map_err(|err| AudioError::Config(err.to_string()))?;
        self.producer = Some(producer);
        Ok(())
    }

    fn run(mut self) {
        if let Err(err) = self.start_sink() {
            self.emit(EngineEvent::Error {
                message: format!("cannot start audio output: {err}"),
            });
            return;
        }

        loop {
            match self.control.try_recv() {
                Ok(command) => {
                    if !self.handle_command(command) {
                        break;
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => break,
            }

            self.poll_device();
            self.produce();
        }

        let _ = self.sink.stop();
    }
}

/// Everything the decode thread needs to start.
struct DecodeThreadInit {
    sink: Box<dyn OutputSink>,
    tap: rtrb::Producer<f32>,
    shared: Arc<Shared>,
    control: Receiver<EngineCommand>,
    events: Sender<EngineEvent>,
    config: EngineConfig,
}

/// Starts the decode thread.
fn decode_loop(init: DecodeThreadInit) {
    let channels = usize::from(init.config.output.channels());
    DecodeThread {
        sink: init.sink,
        producer: None,
        tap: init.tap,
        shared: init.shared,
        control: init.control,
        events: init.events,
        config: init.config,
        session: None,
        next_session: None,
        fade_progress: 0,
        next_start_frame: 0,
        next_scale: 1.0,
        next_delay: 0,
        fade_mixed_frames: 0,
        fade_in_heard: 0,
        fade_consumed_base: 0,
        speed: 1.0,
        processor: None,
        chunk: vec![0.0_f32; DECODE_CHUNK_FRAMES * channels],
        next_chunk: vec![0.0_f32; DECODE_CHUNK_FRAMES * channels],
        reported_underruns: 0,
    }
    .run();
}
