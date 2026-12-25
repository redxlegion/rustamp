//! `DspChain`, `DspStage` and `GainStage` behaviour.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use wa_core::{AudioProcessor, StreamFormat};
use wa_dsp::{
    DspChain, DspStage, Equalizer, EqualizerHandle, EqualizerSettings, GainStage, GainStageHandle,
};

const SAMPLE_RATE: u32 = 44_100;

fn format(channels: u16) -> StreamFormat {
    StreamFormat::new(SAMPLE_RATE, channels).expect("format")
}

/// Doubles every sample, preserving the frame count.
struct DoubleStage;

impl DspStage for DoubleStage {
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize {
        let channels = usize::from(format.channels());
        let written = input.len().min(output.len());
        for (out, sample) in output[..written].iter_mut().zip(&input[..written]) {
            *out = sample * 2.0;
        }
        written / channels
    }
}

/// Writes every input frame twice, returning `2 * input_frames`.
struct ExpandStage;

impl DspStage for ExpandStage {
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize {
        let channels = usize::from(format.channels());
        let mut written = 0usize;
        for frame in input.chunks_exact(channels) {
            for _ in 0..2 {
                if written + channels > output.len() {
                    return written / channels;
                }
                output[written..written + channels].copy_from_slice(frame);
                written += channels;
            }
        }
        written / channels
    }
}

/// Writes only the first `frames / 2` frames.
struct HalveStage;

impl DspStage for HalveStage {
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize {
        let channels = usize::from(format.channels());
        let frames = input.len() / channels;
        let written = ((frames / 2) * channels).min(output.len());
        output[..written].copy_from_slice(&input[..written]);
        written / channels
    }
}

/// Identity stage that records how often `reset` was called.
struct ResetStage {
    resets: Arc<AtomicUsize>,
}

impl DspStage for ResetStage {
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize {
        let channels = usize::from(format.channels());
        let written = input.len().min(output.len());
        output[..written].copy_from_slice(&input[..written]);
        written / channels
    }

    fn reset(&mut self) {
        self.resets.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn gain_stage_applies_gain_plus_preamp() {
    let handle = GainStageHandle::new();
    handle.set_gain_db(6.02);
    let mut stage = GainStage::new(&handle, 0.0);
    let input = [0.5_f32; 8];
    let mut output = [0.0_f32; 16];
    let written = stage.process(&input, &mut output, format(1));
    assert_eq!(written, 8);
    for sample in &output[..8] {
        assert!((*sample - 1.0).abs() < 0.01, "expected ~1.0, got {sample}");
    }

    // The preamp contributes on top of the handle's gain.
    let handle = GainStageHandle::new();
    handle.set_gain_db(0.0);
    let mut stage = GainStage::new(&handle, 6.02);
    let written = stage.process(&input, &mut output, format(1));
    assert_eq!(written, 8);
    for sample in &output[..8] {
        assert!((*sample - 1.0).abs() < 0.01, "expected ~1.0, got {sample}");
    }
}

#[test]
fn gain_stage_reads_the_handle_on_every_call() {
    let handle = GainStageHandle::new();
    handle.set_gain_db(0.0);
    let mut stage = GainStage::new(&handle, 0.0);
    let input = [0.5_f32; 4];
    let mut output = [0.0_f32; 8];
    stage.process(&input, &mut output, format(1));
    assert!((output[0] - 0.5).abs() < 1e-6);

    handle.set_gain_db(6.02);
    stage.process(&input, &mut output, format(1));
    assert!((output[0] - 1.0).abs() < 0.01, "got {}", output[0]);
}

#[test]
fn chain_clamps_expanded_output_to_the_input_frame_count() {
    let mut chain = DspChain::new(vec![Box::new(ExpandStage)]);
    let mut samples = vec![0.1_f32, 0.2, 0.3, 0.4];
    let original_len = samples.len();
    chain.process(&mut samples, format(1));
    assert_eq!(samples.len(), original_len);
    // The stage wrote 0.1, 0.1, 0.2, 0.2, 0.3, 0.3, 0.4, 0.4; the chain keeps
    // only the first `input_frames` of them.
    assert_eq!(samples, vec![0.1, 0.1, 0.2, 0.2]);
}

#[test]
fn chain_silence_pads_a_short_stage_output() {
    let mut chain = DspChain::new(vec![Box::new(HalveStage)]);
    let mut samples = vec![0.25_f32; 8];
    chain.process(&mut samples, format(1));
    assert_eq!(samples.len(), 8);
    assert_eq!(&samples[..4], &[0.25; 4]);
    assert_eq!(&samples[4..], &[0.0; 4]);
}

#[test]
fn chain_runs_stages_in_order() {
    let handle = GainStageHandle::new();
    handle.set_gain_db(6.02);
    let mut chain = DspChain::new(vec![Box::new(GainStage::new(&handle, 0.0))]);
    chain.add(Box::new(DoubleStage));
    let mut samples = vec![0.25_f32; 4];
    chain.process(&mut samples, format(1));
    for sample in &samples {
        assert!((*sample - 1.0).abs() < 0.01, "expected ~1.0, got {sample}");
    }
}

#[test]
fn chain_reset_resets_every_stage() {
    let first = Arc::new(AtomicUsize::new(0));
    let second = Arc::new(AtomicUsize::new(0));
    let mut chain = DspChain::new(vec![
        Box::new(ResetStage {
            resets: Arc::clone(&first),
        }),
        Box::new(ResetStage {
            resets: Arc::clone(&second),
        }),
    ]);
    chain.reset();
    assert_eq!(first.load(Ordering::Relaxed), 1);
    assert_eq!(second.load(Ordering::Relaxed), 1);
}

#[test]
fn empty_chain_leaves_samples_unchanged() {
    let mut chain = DspChain::new(vec![]);
    let mut samples = vec![0.1_f32, -0.2, 0.3];
    chain.process(&mut samples, format(1));
    assert_eq!(samples, vec![0.1, -0.2, 0.3]);
}

#[test]
fn equalizer_as_a_dsp_stage_passes_flat_settings_through() {
    let handle = EqualizerHandle::new(EqualizerSettings {
        enabled: true,
        preamp_db: 0.0,
        bands_db: [0.0; 10],
    });
    let mut equalizer = Equalizer::new(&handle);
    let input: Vec<f32> = (0..4_096)
        .map(|index| {
            (std::f32::consts::TAU * 1_000.0 * index as f32 / SAMPLE_RATE as f32).sin() * 0.25
        })
        .collect();
    let mut output = vec![0.0_f32; 8_192];
    let written = DspStage::process(&mut equalizer, &input, &mut output, format(1));
    assert_eq!(written, input.len());
    let worst = output[..input.len()]
        .iter()
        .zip(&input)
        .map(|(out, expected)| (out - expected).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-4, "flat equalizer changed the signal by {worst}");
}
