//! Spectrum analysis for the visualisation window.
//!
//! The analyser keeps the most recent `fft_size` samples, applies a Hann window and runs
//! an in-place radix-2 FFT into preallocated buffers. Band levels are log-spaced between
//! 40 Hz and 16 kHz and normalised to `0.0..=1.0`, so the visualisation can draw them
//! without knowing anything about magnitudes.
//!
//! Nothing here allocates after construction, and no method blocks — the analyser runs
//! on the UI thread, fed from the engine's visualisation tap.

/// Lowest frequency covered by the band layout, in hertz.
const MIN_BAND_HZ: f32 = 40.0;
/// Highest frequency covered by the band layout, in hertz.
const MAX_BAND_HZ: f32 = 16_000.0;
/// Level, in decibels below a full-scale sine, that maps to `0.0`.
const FLOOR_DB: f32 = -60.0;
/// Sample rate assumed until [`SpectrumAnalyser::set_sample_rate`] says otherwise.
const DEFAULT_SAMPLE_RATE: u32 = 44_100;

/// Fixed-size spectrum analyser fed with PCM samples.
#[derive(Debug)]
pub struct SpectrumAnalyser {
    fft_size: usize,
    band_count: usize,
    sample_rate: u32,
    window: Vec<f32>,
    cos_table: Vec<f32>,
    sin_table: Vec<f32>,
    ring: Vec<f32>,
    write: usize,
    filled: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    magnitudes: Vec<f32>,
    edges: Vec<f32>,
}

impl SpectrumAnalyser {
    /// Creates an analyser with `fft_size` samples per transform and `bands` output bands.
    ///
    /// `fft_size` is clamped to `256..=4096` and rounded down to a power of two; `bands`
    /// is clamped to `1..=256`. The sample rate defaults to 44.1 kHz; call
    /// [`SpectrumAnalyser::set_sample_rate`] when the stream uses a different rate.
    #[must_use]
    pub fn new(fft_size: usize, bands: usize) -> Self {
        let fft_size = clamp_fft_size(fft_size);
        let band_count = bands.clamp(1, 256);

        let mut window = vec![0.0_f32; fft_size];
        hann_window(&mut window);

        let (cos_table, sin_table) = twiddle_tables(fft_size);

        Self {
            fft_size,
            band_count,
            sample_rate: DEFAULT_SAMPLE_RATE,
            window,
            cos_table,
            sin_table,
            ring: vec![0.0_f32; fft_size],
            write: 0,
            filled: 0,
            re: vec![0.0_f32; fft_size],
            im: vec![0.0_f32; fft_size],
            magnitudes: vec![0.0_f32; fft_size / 2],
            edges: vec![0.0_f32; band_count + 1],
        }
        .with_band_edges()
    }

    fn with_band_edges(mut self) -> Self {
        self.recompute_edges();
        self
    }

    /// Declares the sample rate of the samples being pushed.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        if sample_rate == 0 || sample_rate == self.sample_rate {
            return;
        }
        self.sample_rate = sample_rate;
        self.recompute_edges();
    }

    /// Returns the transform size in samples.
    #[must_use]
    pub const fn fft_size(&self) -> usize {
        self.fft_size
    }

    /// Adds one mono sample.
    pub fn push(&mut self, sample: f32) {
        self.ring[self.write] = sample;
        self.write = (self.write + 1) % self.fft_size;
        self.filled = (self.filled + 1).min(self.fft_size);
    }

    /// Adds interleaved samples, downmixing them to mono.
    pub fn push_interleaved(&mut self, samples: &[f32], channels: u16) {
        let channels = usize::from(channels);
        if channels == 0 {
            return;
        }

        let scale = 1.0 / channels as f32;
        for frame in samples.chunks_exact(channels) {
            let mono: f32 = frame.iter().sum::<f32>() * scale;
            self.push(mono);
        }
    }

    /// Fills `out` with the current band levels, each in `0.0..=1.0`.
    ///
    /// At most `bands` values are written; a shorter slice is filled completely.
    pub fn bands(&mut self, out: &mut [f32]) {
        self.transform();

        let reference = self.fft_size as f32 * 0.25;
        let written = out.len().min(self.band_count);
        for (index, slot) in out.iter_mut().enumerate().take(written) {
            *slot = self.band_level(index, reference);
        }
    }

    /// Drops every buffered sample.
    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.write = 0;
        self.filled = 0;
    }

    /// Windowed FFT of the buffered samples into `self.magnitudes`.
    fn transform(&mut self) {
        let available = self.filled;
        let offset = self.fft_size - available;
        let start = (self.write + self.fft_size - available) % self.fft_size;

        for index in 0..self.fft_size {
            let sample = if index < offset {
                0.0
            } else {
                self.ring[(start + index - offset) % self.fft_size]
            };
            self.re[index] = sample * self.window[index];
            self.im[index] = 0.0;
        }

        fft_in_place(&mut self.re, &mut self.im, &self.cos_table, &self.sin_table);

        for (index, magnitude) in self.magnitudes.iter_mut().enumerate() {
            *magnitude = self.re[index].hypot(self.im[index]);
        }
    }

    /// Highest magnitude inside band `index`, normalised to `0.0..=1.0`.
    fn band_level(&self, index: usize, reference: f32) -> f32 {
        let low = self.edges[index];
        let high = self.edges[index + 1];
        let limit = self.magnitudes.len();

        let first = bin_index(low, limit);
        let last = bin_index(high, limit);
        let (first, last) = if last > first {
            (first, last)
        } else {
            // Narrow bands cover less than one bin: use the bin nearest their centre.
            let bin = bin_index(f32::midpoint(low, high), limit.saturating_sub(1));
            (bin, bin + 1)
        };

        let peak = self.magnitudes[first..last]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max);
        if peak <= 0.0 {
            return 0.0;
        }

        let db = 20.0 * (peak / reference).log10();
        ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
    }

    fn recompute_edges(&mut self) {
        let bins_per_hertz = self.fft_size as f32 / self.sample_rate as f32;
        let ratio = MAX_BAND_HZ / MIN_BAND_HZ;
        for (index, edge) in self.edges.iter_mut().enumerate() {
            let position = index as f32 / self.band_count as f32;
            let frequency = MIN_BAND_HZ * ratio.powf(position);
            *edge = frequency * bins_per_hertz;
        }
    }
}

/// Fills `out` with a Hann window of `out.len()` points.
pub fn hann_window(out: &mut [f32]) {
    let len = out.len();
    if len <= 1 {
        out.fill(1.0);
        return;
    }

    for (index, weight) in out.iter_mut().enumerate() {
        *weight = 0.5 * (1.0 - (std::f32::consts::TAU * index as f32 / (len - 1) as f32).cos());
    }
}

/// Computes the Hann-windowed magnitude spectrum of `input`.
///
/// `input` is truncated to the largest power of two that fits; `out` receives
/// `min(out.len(), n / 2)` magnitudes, one per bin up to the Nyquist frequency.
///
/// This helper allocates and is meant for tests and offline analysis; the
/// [`SpectrumAnalyser`] uses the same transform without allocating.
pub fn magnitude_spectrum(input: &[f32], out: &mut [f32]) {
    if input.is_empty() {
        out.fill(0.0);
        return;
    }
    let size = input.len().next_power_of_two();
    let size = if size > input.len() { size / 2 } else { size };
    if size == 0 {
        out.fill(0.0);
        return;
    }

    let mut window = vec![0.0_f32; size];
    hann_window(&mut window);

    let mut re: Vec<f32> = input[..size]
        .iter()
        .zip(&window)
        .map(|(sample, weight)| sample * weight)
        .collect();
    let mut im = vec![0.0_f32; size];
    let (cos_table, sin_table) = twiddle_tables(size);
    fft_in_place(&mut re, &mut im, &cos_table, &sin_table);

    let bins = out.len().min(size / 2);
    for (index, slot) in out.iter_mut().enumerate().take(bins) {
        *slot = re[index].hypot(im[index]);
    }
}

/// Clamps a requested transform size to a usable power of two.
fn clamp_fft_size(requested: usize) -> usize {
    let clamped = requested.clamp(256, 4_096);
    clamped.next_power_of_two().min(4_096)
}

/// Converts a band edge expressed in bins into an index, clamped to `limit`.
fn bin_index(value: f32, limit: usize) -> usize {
    // Band edges are derived from the transform size, so they always fit; the lint is
    // about the general case, not this one.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = value.round().max(0.0) as usize;
    index.min(limit)
}

/// Cosine and sine tables for a transform of `size` points.
fn twiddle_tables(size: usize) -> (Vec<f32>, Vec<f32>) {
    let half = size / 2;
    let mut cos_table = Vec::with_capacity(half);
    let mut sin_table = Vec::with_capacity(half);
    for index in 0..half {
        let angle = std::f32::consts::TAU * index as f32 / size as f32;
        let (sin, cos) = angle.sin_cos();
        cos_table.push(cos);
        sin_table.push(sin);
    }
    (cos_table, sin_table)
}

/// In-place iterative radix-2 Cooley-Tukey transform.
fn fft_in_place(re: &mut [f32], im: &mut [f32], cos_table: &[f32], sin_table: &[f32]) {
    let size = re.len();
    if size < 2 {
        return;
    }

    // Bit-reversal permutation.
    let mut target = 0;
    for index in 1..size {
        let mut bit = size >> 1;
        while target & bit != 0 {
            target ^= bit;
            bit >>= 1;
        }
        target |= bit;
        if index < target {
            re.swap(index, target);
            im.swap(index, target);
        }
    }

    let mut span = 2;
    while span <= size {
        let half = span / 2;
        let step = size / span;
        for start in (0..size).step_by(span) {
            for offset in 0..half {
                let twiddle = offset * step;
                let wr = cos_table[twiddle];
                let wi = -sin_table[twiddle];

                let left = start + offset;
                let right = left + half;

                let tr = re[right] * wr - im[right] * wi;
                let ti = re[right] * wi + im[right] * wr;

                re[right] = re[left] - tr;
                im[right] = im[left] - ti;
                re[left] += tr;
                im[left] += ti;
            }
        }
        span <<= 1;
    }
}
