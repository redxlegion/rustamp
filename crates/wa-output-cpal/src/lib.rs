//! Audio output backed by [cpal](https://docs.rs/cpal).
//!
//! The sink plays 32-bit float audio at exactly the format the engine produces, so the
//! engine and the device always agree on rate and channel count
//! ([ADR-0005](../../../docs/architecture/adr/0005-output-backend-cpal.md)).
//!
//! Device errors are recorded as atomic codes on the callback thread and turned into
//! messages when the engine polls them, so the real-time path never allocates or locks.
//!
//! The body of the output callback is split into [`fill_output`], which pulls the audio,
//! and [`update_latency`], which publishes the backend's latency estimate. Both are
//! public so the allocation-free property of the real-time path is asserted over the
//! shipped code; what that proof covers is stated on each of them.

#![forbid(unsafe_code)]

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Data, Device, DeviceId, Host, SampleFormat, Stream, StreamConfig};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use wa_audio::{AudioSource, OutputError, OutputSink, SinkConfig};

/// Fills `samples` from `source`.
///
/// This is the audio half of the cpal output callback, which runs on the audio thread.
/// It is extracted so the allocation-free property of the real-time path can be asserted
/// over the shipped code instead of a copy of it. It must not allocate, lock, log or
/// block.
///
/// The proof covers this function only: that the pull from the source allocates nothing.
/// What the source does while it is pulled is the source's own business, and the engine's
/// ring source is proved allocation-free by `wa-audio`'s own test.
pub fn fill_output(source: &mut dyn AudioSource, samples: &mut [f32]) {
    source.fill(samples);
}

/// Publishes the latency the backend reports for the buffer it is handing over.
///
/// The backend predicts when the buffer reaches the device; the delta from the callback
/// instant is the latency the position clock must discount. This is the timing half of
/// the cpal output callback, extracted for the same reason as [`fill_output`]: it must
/// not allocate, lock, log or block either.
///
/// The proof covers this function only: that the timestamp arithmetic and the atomic
/// store allocate nothing. Reading the timestamp itself is cpal's own accessor.
pub fn update_latency(
    latency_frames: &AtomicU64,
    sample_rate: f64,
    timestamp: cpal::OutputStreamTimestamp,
) {
    if let Some(delay) = timestamp
        .playback
        .checked_duration_since(timestamp.callback)
    {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let frames = (delay.as_secs_f64() * sample_rate).round() as u64;
        latency_frames.store(frames, Ordering::Relaxed);
    }
}

/// How the sink chooses its output device.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeviceSelector {
    /// The system default output device.
    #[default]
    Default,
    /// A device identified by the string form of its [`DeviceId`].
    Id(String),
}

/// A selectable output device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Stable identifier, suitable for persisting in configuration.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Whether this is the system default output device.
    pub is_default: bool,
}

/// Lists the output devices of the default host.
///
/// # Errors
///
/// Returns an error when the host cannot be queried.
pub fn list_devices() -> Result<Vec<DeviceInfo>, OutputError> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());

    let devices = host
        .output_devices()
        .map_err(|err| OutputError::Stream(err.to_string()))?;

    let mut infos = Vec::new();
    for device in devices {
        let Ok(id) = device.id() else {
            continue;
        };
        let id = id.to_string();
        let name = device.description().map_or_else(
            |_| "unknown device".to_owned(),
            |description| description.name().to_owned(),
        );
        let is_default = default_id.as_deref() == Some(id.as_str());
        infos.push(DeviceInfo {
            id,
            name,
            is_default,
        });
    }

    Ok(infos)
}

/// Returns the format the engine should produce for the selected device.
///
/// # Errors
///
/// Returns an error when the device is missing or cannot be queried.
pub fn preferred_config(selector: &DeviceSelector) -> Result<SinkConfig, OutputError> {
    let device = select_device(&cpal::default_host(), selector)?;
    let config = device
        .default_output_config()
        .map_err(|err| OutputError::Stream(err.to_string()))?;

    Ok(SinkConfig {
        sample_rate: config.sample_rate(),
        channels: config.channels(),
    })
}

fn select_device(host: &Host, selector: &DeviceSelector) -> Result<Device, OutputError> {
    match selector {
        DeviceSelector::Default => host.default_output_device().ok_or(OutputError::NoDevice),
        DeviceSelector::Id(id) => {
            let parsed: DeviceId = id
                .parse()
                .map_err(|_| OutputError::DeviceNotFound(id.clone()))?;
            host.device_by_id(&parsed)
                .ok_or_else(|| OutputError::DeviceNotFound(id.clone()))
        }
    }
}

/// Errors observed on the device callback thread.
///
/// Only codes and counts are stored, because the callback may run on the real-time thread.
#[derive(Debug, Default)]
struct DeviceErrors {
    code: AtomicU8,
    count: AtomicU64,
}

impl DeviceErrors {
    fn record(&self, error: &cpal::Error) {
        let code = match error.kind() {
            cpal::ErrorKind::DeviceNotAvailable => 1,
            cpal::ErrorKind::StreamInvalidated => 2,
            _ => 3,
        };
        self.code.store(code, Ordering::Relaxed);
        self.count.fetch_add(1, Ordering::Relaxed);
    }

    fn take(&self) -> Option<OutputError> {
        let count = self.count.swap(0, Ordering::Relaxed);
        if count == 0 {
            return None;
        }

        let reason = match self.code.load(Ordering::Relaxed) {
            1 => "the audio device is no longer available",
            2 => "the audio stream was invalidated by the system",
            _ => "the audio backend reported an error",
        };
        Some(OutputError::Stream(format!("{reason} ({count} report(s))")))
    }
}

/// An output backend that plays through a cpal device.
pub struct CpalSink {
    selector: DeviceSelector,
    device: Option<Device>,
    stream_config: Option<StreamConfig>,
    config: Option<SinkConfig>,
    stream: Option<Stream>,
    /// The configured device failed and the sink fell back to the default
    /// device; sticky for the session.
    use_default: bool,
    errors: Arc<DeviceErrors>,
    latency_frames: Arc<AtomicU64>,
    description: String,
}

impl CpalSink {
    /// Creates a sink for the given device selection.
    pub fn new(selector: DeviceSelector) -> Self {
        Self {
            selector,
            device: None,
            stream_config: None,
            config: None,
            stream: None,
            use_default: false,
            errors: Arc::new(DeviceErrors::default()),
            latency_frames: Arc::new(AtomicU64::new(0)),
            description: String::new(),
        }
    }

    /// Selects a device and negotiates an F32 stream configuration for it.
    fn negotiate(
        selector: &DeviceSelector,
        config: SinkConfig,
    ) -> Result<(Device, StreamConfig), OutputError> {
        let device = select_device(&cpal::default_host(), selector)?;
        let stream_config = device
            .supported_output_configs()
            .map_err(|err| OutputError::Stream(err.to_string()))?
            .filter(|range| range.sample_format() == SampleFormat::F32)
            .filter(|range| range.channels() == config.channels)
            .find(|range| {
                range.min_sample_rate() <= config.sample_rate
                    && range.max_sample_rate() >= config.sample_rate
            })
            .map(|range| range.with_sample_rate(config.sample_rate).config())
            .ok_or(OutputError::UnsupportedFormat {
                sample_rate: config.sample_rate,
                channels: config.channels,
            })?;
        Ok((device, stream_config))
    }

    /// Returns the device selection.
    pub const fn selector(&self) -> &DeviceSelector {
        &self.selector
    }
}

impl std::fmt::Debug for CpalSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CpalSink")
            .field("selector", &self.selector)
            .field("description", &self.description)
            .field("streaming", &self.stream.is_some())
            .finish_non_exhaustive()
    }
}

impl OutputSink for CpalSink {
    fn open(&mut self, config: SinkConfig) -> Result<(), OutputError> {
        let (device, stream_config) = Self::negotiate(&self.selector, config)?;

        let name = device.description().map_or_else(
            |_| "unknown device".to_owned(),
            |description| description.name().to_owned(),
        );
        self.description = format!("cpal output: {name}");

        self.device = Some(device);
        self.stream_config = Some(stream_config);
        self.config = Some(config);
        Ok(())
    }

    fn start(&mut self, source: Box<dyn AudioSource>) -> Result<(), OutputError> {
        if self.use_default {
            // The configured device failed earlier; stay on the default device.
            if let Some(config) = self.config {
                let (device, stream_config) = Self::negotiate(&DeviceSelector::Default, config)?;
                self.device = Some(device);
                self.stream_config = Some(stream_config);
            }
        }

        let device = self
            .device
            .as_ref()
            .ok_or_else(|| OutputError::Stream("the sink was not opened".to_owned()))?;
        let stream_config = self
            .stream_config
            .ok_or_else(|| OutputError::Stream("the sink was not opened".to_owned()))?;

        let mut source = source;
        let errors = Arc::clone(&self.errors);
        let latency = Arc::clone(&self.latency_frames);
        let sample_rate = f64::from(stream_config.sample_rate);

        let stream = match device.build_output_stream_raw(
            stream_config,
            SampleFormat::F32,
            move |data: &mut Data, info: &cpal::OutputCallbackInfo| {
                update_latency(&latency, sample_rate, info.timestamp());
                if let Some(samples) = data.as_slice_mut::<f32>() {
                    fill_output(&mut *source, samples);
                }
            },
            move |error: cpal::Error| errors.record(&error),
            None,
        ) {
            Ok(stream) => stream,
            Err(err) => {
                // The configured device is dead: fall back to the default
                // device on the next start and stay on it.
                self.use_default = true;
                return Err(OutputError::Stream(err.to_string()));
            }
        };

        match stream.play() {
            Ok(()) => {
                self.stream = Some(stream);
                Ok(())
            }
            Err(err) => {
                self.use_default = true;
                Err(OutputError::Stream(err.to_string()))
            }
        }
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        if let Some(stream) = self.stream.take() {
            let _ = stream.pause();
            drop(stream);
        }
        Ok(())
    }

    fn latency_frames(&self) -> u64 {
        self.latency_frames.load(Ordering::Relaxed)
    }

    fn description(&self) -> String {
        if self.description.is_empty() {
            "cpal output (not opened)".to_owned()
        } else {
            self.description.clone()
        }
    }

    fn take_error(&mut self) -> Option<OutputError> {
        self.errors.take()
    }
}

#[cfg(test)]
mod tests {
    use super::{CpalSink, DeviceSelector};
    use wa_audio::OutputSink;

    #[test]
    fn unknown_device_ids_are_reported() {
        let mut sink = CpalSink::new(DeviceSelector::Id("definitely-not-a-device".to_owned()));
        let err = sink
            .open(wa_audio::SinkConfig {
                sample_rate: 48_000,
                channels: 2,
            })
            .expect_err("an unknown device must not open");

        assert!(
            matches!(err, wa_audio::OutputError::DeviceNotFound(_)),
            "unexpected error: {err}"
        );
        assert_eq!(sink.description(), "cpal output (not opened)");
    }

    #[test]
    fn starting_before_opening_is_an_error() {
        let mut sink = CpalSink::new(DeviceSelector::Default);
        let err = sink
            .start(Box::new(Silent))
            .expect_err("starting without open must fail");

        assert!(err.to_string().contains("not opened"));
    }

    #[test]
    fn listing_devices_never_panics() {
        // CI machines often have no audio device; the contract is that this reports an
        // error or an empty list instead of crashing.
        match super::list_devices() {
            Ok(devices) => {
                for device in devices {
                    assert_ne!(device.id, "");
                    assert_ne!(device.name, "");
                }
            }
            Err(err) => assert_ne!(err.to_string(), ""),
        }
    }

    struct Silent;

    impl wa_audio::AudioSource for Silent {
        fn channels(&self) -> u16 {
            2
        }

        fn fill(&mut self, out: &mut [f32]) -> usize {
            out.fill(0.0);
            0
        }
    }
}
