//! Spectrum analyser behaviour, checked against signals with known spectra.

use wa_dsp::{SpectrumAnalyser, hann_window, magnitude_spectrum};

const SAMPLE_RATE: f32 = 44_100.0;

fn sine(frequency: f32, samples: usize) -> Vec<f32> {
    (0..samples)
        .map(|index| (std::f32::consts::TAU * frequency * index as f32 / SAMPLE_RATE).sin())
        .collect()
}

fn spectrum(input: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0_f32; input.len() / 2];
    magnitude_spectrum(input, &mut out);
    out
}

#[test]
fn a_sine_lands_in_its_own_bin() {
    let size = 4_096;
    let magnitudes = spectrum(&sine(1_000.0, size));

    // A test-only bin index: the value is a small positive number by construction.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let expected = (1_000.0 * size as f32 / SAMPLE_RATE).round() as usize;
    let peak = magnitudes
        .iter()
        .enumerate()
        .max_by(|left, right| left.1.total_cmp(right.1))
        .map(|(index, _)| index)
        .expect("a spectrum");

    assert!(
        peak.abs_diff(expected) <= 1,
        "peak bin {peak} is not within one bin of {expected}"
    );
}

#[test]
fn parseval_holds_for_the_windowed_signal() {
    let size = 4_096;
    let input = sine(440.0, size);
    let magnitudes = spectrum(&input);

    let mut window = vec![0.0_f32; size];
    hann_window(&mut window);
    let windowed_energy: f32 = input
        .iter()
        .zip(&window)
        .map(|(sample, weight)| (sample * weight) * (sample * weight))
        .sum();

    let spectral_energy: f32 = magnitudes
        .iter()
        .map(|magnitude| magnitude * magnitude)
        .sum();
    // Parseval's identity covers every bin; `magnitude_spectrum` stops at Nyquist, and a
    // real signal mirrors its positive bins onto the negative ones, so half the energy
    // lands in the bins we keep (DC and Nyquist are negligible for a tone).
    let expected = size as f32 * windowed_energy / 2.0;

    let error = (spectral_energy - expected).abs() / expected;
    assert!(
        error < 0.01,
        "spectral energy {spectral_energy} deviates from {expected} by {error}"
    );
}

#[test]
fn silence_produces_zero_bands() {
    let mut analyser = SpectrumAnalyser::new(1_024, 16);
    for _ in 0..2_048 {
        analyser.push(0.0);
    }

    let mut bands = [1.0_f32; 16];
    analyser.bands(&mut bands);

    assert!(
        bands.iter().all(|band| *band == 0.0),
        "silence must produce zero bands, got {bands:?}"
    );
}

#[test]
fn bands_stay_within_the_unit_range() {
    let mut analyser = SpectrumAnalyser::new(1_024, 24);
    for sample in sine(1_000.0, 4_096) {
        analyser.push(sample * 4.0);
    }

    let mut bands = [0.0_f32; 24];
    analyser.bands(&mut bands);

    assert!(
        bands.iter().all(|band| (0.0..=1.0).contains(band)),
        "bands must be normalised, got {bands:?}"
    );
}

#[test]
fn low_tones_fill_low_bands_and_high_tones_fill_high_bands() {
    let mut low = SpectrumAnalyser::new(2_048, 16);
    for sample in sine(100.0, 4_096) {
        low.push(sample);
    }
    let mut low_bands = [0.0_f32; 16];
    low.bands(&mut low_bands);

    let mut high = SpectrumAnalyser::new(2_048, 16);
    for sample in sine(10_000.0, 4_096) {
        high.push(sample);
    }
    let mut high_bands = [0.0_f32; 16];
    high.bands(&mut high_bands);

    let peak_index = |bands: &[f32]| {
        bands
            .iter()
            .enumerate()
            .max_by(|left, right| left.1.total_cmp(right.1))
            .map(|(index, _)| index)
            .expect("bands")
    };

    assert!(
        peak_index(&low_bands) < peak_index(&high_bands),
        "low peak {} is not below high peak {}",
        peak_index(&low_bands),
        peak_index(&high_bands)
    );
    assert!(
        low_bands[0] > low_bands[15],
        "a 100 Hz tone must not peak in the top band: {low_bands:?}"
    );
}

#[test]
fn push_interleaved_downmixes_to_mono() {
    let mono = sine(1_000.0, 4_096);
    let mut interleaved = Vec::with_capacity(mono.len() * 2);
    for sample in &mono {
        interleaved.push(*sample);
        interleaved.push(*sample);
    }

    let mut mono_analyser = SpectrumAnalyser::new(1_024, 16);
    for sample in &mono {
        mono_analyser.push(*sample);
    }
    let mut expected = [0.0_f32; 16];
    mono_analyser.bands(&mut expected);

    let mut stereo_analyser = SpectrumAnalyser::new(1_024, 16);
    stereo_analyser.push_interleaved(&interleaved, 2);
    let mut actual = [0.0_f32; 16];
    stereo_analyser.bands(&mut actual);

    for (index, (left, right)) in actual.iter().zip(&expected).enumerate() {
        assert!(
            (left - right).abs() < 1e-4,
            "band {index} differs: {left} vs {right}"
        );
    }
}

#[test]
fn out_of_range_fft_sizes_are_clamped() {
    for size in [0_usize, 1, 1_000, 1 << 20] {
        let mut analyser = SpectrumAnalyser::new(size, 16);
        for sample in sine(440.0, 4_096) {
            analyser.push(sample);
        }

        let mut bands = [0.0_f32; 16];
        analyser.bands(&mut bands);

        assert!(
            bands.iter().all(|band| band.is_finite()),
            "size {size} produced non-finite bands: {bands:?}"
        );
    }
}

#[test]
fn reset_forgets_buffered_samples() {
    let mut analyser = SpectrumAnalyser::new(1_024, 16);
    for sample in sine(1_000.0, 4_096) {
        analyser.push(sample);
    }

    analyser.reset();
    for _ in 0..2_048 {
        analyser.push(0.0);
    }

    let mut bands = [1.0_f32; 16];
    analyser.bands(&mut bands);
    assert!(
        bands.iter().all(|band| *band == 0.0),
        "reset must drop earlier samples, got {bands:?}"
    );
}
