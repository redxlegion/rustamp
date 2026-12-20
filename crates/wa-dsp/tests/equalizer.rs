//! Equalizer behaviour, measured on real signals rather than on coefficients.

use wa_core::StreamFormat;
use wa_dsp::{EQ_BAND_HZ, Equalizer, EqualizerHandle, EqualizerSettings, db_to_gain};

const SAMPLE_RATE: u32 = 44_100;

fn format(channels: u16) -> StreamFormat {
    StreamFormat::new(SAMPLE_RATE, channels).expect("format")
}

fn sine(frequency: f32, samples: usize) -> Vec<f32> {
    (0..samples)
        .map(|index| {
            let phase = std::f32::consts::TAU * frequency * index as f32 / SAMPLE_RATE as f32;
            phase.sin() * 0.25
        })
        .collect()
}

fn rms(samples: &[f32]) -> f32 {
    let squares: f32 = samples.iter().map(|sample| sample * sample).sum();
    (squares / samples.len() as f32).sqrt()
}

fn settings(preamp_db: f32, bands_db: [f32; 10]) -> EqualizerSettings {
    EqualizerSettings {
        enabled: true,
        preamp_db,
        bands_db,
    }
}

fn flat() -> [f32; 10] {
    [0.0; 10]
}

/// Runs `settle` samples through the equalizer, then returns the RMS of the next
/// `measure` samples divided by the RMS of the unprocessed input.
fn steady_state_ratio(
    handle: &EqualizerHandle,
    frequency: f32,
    settle: usize,
    measure: usize,
) -> f32 {
    let input = sine(frequency, settle + measure);
    let mut buffer = input.clone();
    let mut equalizer = Equalizer::new(handle);
    equalizer.set_sample_rate(SAMPLE_RATE);
    equalizer.process(&mut buffer, format(1));

    rms(&buffer[settle..]) / rms(&input[settle..])
}

#[test]
fn db_to_gain_matches_the_decibel_definition() {
    assert!((db_to_gain(0.0) - 1.0).abs() < 1e-6);
    assert!((db_to_gain(6.0) - 1.995_263).abs() < 1e-4);
    assert!((db_to_gain(-12.0) - 0.251_189).abs() < 1e-4);
}

#[test]
fn flat_settings_reproduce_the_input() {
    let handle = EqualizerHandle::new(settings(0.0, flat()));
    let mut buffer = sine(1_000.0, 4_096);
    let input = buffer.clone();

    let mut equalizer = Equalizer::new(&handle);
    equalizer.process(&mut buffer, format(1));

    let worst = buffer
        .iter()
        .zip(&input)
        .map(|(out, expected)| (out - expected).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-4, "flat equalizer changed the signal by {worst}");
}

#[test]
fn a_boosted_band_increases_energy_at_its_centre() {
    let mut bands = flat();
    bands[4] = 12.0;
    let handle = EqualizerHandle::new(settings(0.0, bands));

    let ratio = steady_state_ratio(&handle, EQ_BAND_HZ[4], 8_192, 4_096);

    assert!(
        (3.5..=4.5).contains(&ratio),
        "expected roughly +12 dB at the band centre, measured {ratio}"
    );
}

#[test]
fn a_cut_band_attenuates_its_centre() {
    let mut bands = flat();
    bands[4] = -12.0;
    let handle = EqualizerHandle::new(settings(0.0, bands));

    let ratio = steady_state_ratio(&handle, EQ_BAND_HZ[4], 8_192, 4_096);

    assert!(
        (0.2..=0.3).contains(&ratio),
        "expected roughly -12 dB at the band centre, measured {ratio}"
    );
}

#[test]
fn preamp_scales_the_whole_signal() {
    let handle = EqualizerHandle::new(settings(6.0, flat()));

    let ratio = steady_state_ratio(&handle, 1_000.0, 2_048, 4_096);

    assert!(
        (1.9..=2.1).contains(&ratio),
        "expected roughly +6 dB from the preamp, measured {ratio}"
    );
}

#[test]
fn out_of_range_settings_are_clamped() {
    let mut bands = flat();
    bands[0] = 40.0;
    let handle = EqualizerHandle::new(settings(0.0, bands));

    let ratio = steady_state_ratio(&handle, EQ_BAND_HZ[0], 8_192, 4_096);

    assert!(
        ratio < 4.6,
        "a 40 dB request must clamp to +12 dB, measured {ratio}"
    );
    assert!(
        ratio.is_finite(),
        "the equalizer produced a non-finite gain"
    );
}

#[test]
fn disabled_equalizer_is_transparent() {
    let mut bands = [12.0; 10];
    bands[0] = 12.0;
    let handle = EqualizerHandle::new(EqualizerSettings {
        enabled: false,
        preamp_db: 12.0,
        bands_db: bands,
    });

    let mut buffer = sine(1_000.0, 2_048);
    let input = buffer.clone();
    let mut equalizer = Equalizer::new(&handle);
    equalizer.process(&mut buffer, format(1));

    assert_eq!(buffer, input, "a disabled equalizer must not touch samples");
}

#[test]
fn settings_changes_apply_without_recreating_the_processor() {
    let mut bands = flat();
    bands[4] = 12.0;
    let handle = EqualizerHandle::new(settings(0.0, bands));
    let mut equalizer = Equalizer::new(&handle);

    let mut block = sine(1_000.0, 4_096);
    equalizer.process(&mut block, format(1));

    handle.set(settings(0.0, flat()));
    assert_eq!(handle.settings().bands_db, flat());

    let input = sine(1_000.0, 8_192 + 4_096);
    let mut buffer = input.clone();
    equalizer.process(&mut buffer, format(1));

    let ratio = rms(&buffer[8_192..]) / rms(&input[8_192..]);
    assert!(
        (0.99..=1.01).contains(&ratio),
        "the new settings must apply to later blocks, measured {ratio}"
    );
}

#[test]
fn stereo_channels_are_processed_independently() {
    let mut bands = flat();
    bands[4] = 6.0;
    let handle = EqualizerHandle::new(settings(0.0, bands));

    let mono = sine(1_000.0, 4_096);
    let mut interleaved = Vec::with_capacity(mono.len() * 2);
    for sample in &mono {
        interleaved.push(*sample);
        interleaved.push(0.0);
    }

    let mut reference = mono.clone();
    let mut mono_equalizer = Equalizer::new(&handle);
    mono_equalizer.process(&mut reference, format(1));

    let mut stereo_equalizer = Equalizer::new(&handle);
    stereo_equalizer.process(&mut interleaved, format(2));

    for (index, expected) in reference.iter().enumerate() {
        let left = interleaved[index * 2];
        let right = interleaved[index * 2 + 1];
        assert!(
            (left - expected).abs() < 1e-6,
            "left channel diverged at frame {index}: {left} vs {expected}"
        );
        assert_eq!(right, 0.0, "a silent channel must stay silent");
    }
}

#[test]
fn reset_clears_filter_state() {
    let mut bands = flat();
    bands[4] = 12.0;
    let handle = EqualizerHandle::new(settings(0.0, bands));

    let block = sine(1_000.0, 2_048);

    let mut used = Equalizer::new(&handle);
    let mut warmup = block.clone();
    used.process(&mut warmup, format(1));
    used.reset();
    let mut after_reset = block.clone();
    used.process(&mut after_reset, format(1));

    let mut fresh = Equalizer::new(&handle);
    let mut expected = block.clone();
    fresh.process(&mut expected, format(1));

    assert_eq!(after_reset, expected, "reset must return to a fresh state");
}
