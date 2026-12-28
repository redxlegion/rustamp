//! Spectrum analysis for the visualisation window.
//!
//! The analyser keeps the most recent `fft_size` samples, applies a Hann window and runs
//! an in-place radix-2 FFT into preallocated buffers. The band levels follow the
//! classic Winamp spectrum analyser: `bands` semitones, each covering the FFT bins
//! between `warp(x) + 1` and `warp(x + 1) + 1` with
//! `warp(x) = (2^(x/12) - 1) * 255 / 2^(bands/12)`, the bin magnitudes inside the
//! range interpolated and summed, scaled by a half and clamped to 255, then
//! normalised to `0.0..=1.0`, so the visualisation can draw them without knowing
//! anything about magnitudes.
//!
//! Nothing here allocates after construction, and no method blocks — the analyser runs
//! on the UI thread, fed from the engine's visualisation tap.
/// Number of bins in each [`SpectrumFrame`] spectrum and waveform array.
pub const SPECTRUM_BINS: usize = 576;
/// Samples per channel in the transform behind [`SpectrumAnalyser::frame`].
pub const WINDOW_SIZE: usize = 512;
/// Level, in decibels, below which frame spectra are floored.
const FRAME_FLOOR_DB: f32 = -90.0;

/// One analyser snapshot: a 576-bin spectrum and a 576-sample waveform per channel.
///
/// Spectra are in decibels, floored at −90 dB and linearly interpolated from a
/// 512-point Hann FFT of the most recent [`WINDOW_SIZE`] samples per channel;
/// waveforms are the most recent [`SPECTRUM_BINS`] samples per channel, in
/// chronological order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectrumFrame {
    /// Spectrum in decibels, `[channel][bin]`.
    pub spectrum: [[f32; SPECTRUM_BINS]; 2],
    /// Most recent samples, `[channel][sample]`.
    pub waveform: [[f32; SPECTRUM_BINS]; 2],
}

/// Fixed-size spectrum analyser fed with PCM samples.
#[derive(Debug)]
pub struct SpectrumAnalyser {
    fft_size: usize,
    band_count: usize,
    window: Vec<f32>,
    cos_table: Vec<f32>,
    sin_table: Vec<f32>,
    ring: Vec<f32>,
    write: usize,
    filled: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    magnitudes: Vec<f32>,
    channel_ring: [[f32; SPECTRUM_BINS]; 2],
    channel_write: [usize; 2],
    channel_filled: [usize; 2],
}

impl SpectrumAnalyser {
    /// Creates an analyser with `fft_size` samples per transform and `bands` output bands.
    ///
    /// `fft_size` is clamped to `256..=4096` and rounded down to a power of two; `bands`
    /// is clamped to `1..=256`.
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
            window,
            cos_table,
            sin_table,
            ring: vec![0.0_f32; fft_size],
            write: 0,
            filled: 0,
            re: vec![0.0_f32; fft_size],
            im: vec![0.0_f32; fft_size],
            magnitudes: vec![0.0_f32; fft_size / 2],
            channel_ring: [[0.0_f32; SPECTRUM_BINS]; 2],
            channel_write: [0; 2],
            channel_filled: [0; 2],
        }
    }

    /// Returns the transform size in samples.
    #[must_use]
    pub const fn fft_size(&self) -> usize {
        self.fft_size
    }

    /// Adds one mono sample, duplicated into both channels for [`SpectrumAnalyser::frame`].
    ///
    /// The classic analyser sums the two channel buffers before the FFT, so a
    /// mono stream is doubled into the mono ring, as if both buffers had
    /// received it.
    pub fn push(&mut self, sample: f32) {
        self.push_mono(2.0 * sample);
        self.push_channel(0, sample);
        self.push_channel(1, sample);
    }

    /// Adds interleaved samples, summing the first two channels into the mono
    /// ring behind [`SpectrumAnalyser::bands`] and keeping the first two
    /// channels separate for [`SpectrumAnalyser::frame`].
    pub fn push_interleaved(&mut self, samples: &[f32], channels: u16) {
        let channels = usize::from(channels);
        if channels == 0 {
            return;
        }

        for frame in samples.chunks_exact(channels) {
            let mono = if channels == 1 {
                // A mono stream is duplicated into both channel buffers.
                2.0 * frame[0]
            } else {
                frame[0] + frame.get(1).copied().unwrap_or(0.0)
            };
            self.push_mono(mono);
            if channels == 1 {
                self.push_channel(0, frame[0]);
                self.push_channel(1, frame[0]);
            } else {
                self.push_channel(0, frame[0]);
                self.push_channel(1, frame[1]);
            }
        }
    }

    /// Records `sample` in the mono ring behind [`SpectrumAnalyser::bands`].
    fn push_mono(&mut self, sample: f32) {
        self.ring[self.write] = sample;
        self.write = (self.write + 1) % self.fft_size;
        self.filled = (self.filled + 1).min(self.fft_size);
    }

    /// Records `sample` in `channel`'s ring behind [`SpectrumAnalyser::frame`].
    fn push_channel(&mut self, channel: usize, sample: f32) {
        self.channel_ring[channel][self.channel_write[channel]] = sample;
        self.channel_write[channel] = (self.channel_write[channel] + 1) % SPECTRUM_BINS;
        self.channel_filled[channel] = (self.channel_filled[channel] + 1).min(SPECTRUM_BINS);
    }

    /// Fills `out` with the current band levels, each in `0.0..=1.0`.
    ///
    /// At most `bands` values are written; a shorter slice is filled completely.
    pub fn bands(&mut self, out: &mut [f32]) {
        self.transform();

        // The semitone mapping: `bla` spreads the `band_count` semitones over
        // the 255 bins above DC, exactly as the classic analyser does.
        let bla = 255.0 / 2.0f32.powf(self.band_count as f32 / 12.0);
        let written = out.len().min(self.band_count);
        for (index, slot) in out.iter_mut().enumerate().take(written) {
            *slot = self.semitone_level(index, bla);
        }
    }

    /// Level of semitone band `index`, from the magnitudes of the last transform.
    ///
    /// The band covers FFT bins `[warp(index) + 1, warp(index + 1) + 1]`; the
    /// magnitudes inside the range are Hermite-interpolated at the fractional
    /// edges and summed, then scaled by a half and clamped to 255.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn semitone_level(&self, index: usize, bla: f32) -> f32 {
        let lo = warp(index, bla) + 1.0;
        let hi = warp(index + 1, bla) + 1.0;
        let mag = &self.magnitudes;
        let last_bin = mag.len().saturating_sub(1);
        let start = lo.floor() as usize;
        if start > last_bin {
            return 0.0;
        }
        let end = (hi.floor() as usize).min(255).min(last_bin);

        let mut value = 0.0_f32;
        let mut bin = start;
        let mut first = true;
        loop {
            let mut mult = if first { (bin + 1) as f32 - lo } else { 0.0 };
            if bin == end {
                mult = hi - bin as f32;
            }
            if first || bin == end {
                let x = if first { lo - bin as f32 } else { 0.0 };
                let y0 = mag[bin.saturating_sub(1)];
                let y1 = mag[bin];
                let y2 = if bin < last_bin { mag[bin + 1] } else { 0.0 };
                let y3 = if bin + 1 < last_bin {
                    mag[bin + 2]
                } else {
                    0.0
                };
                value += hermite(x, y0, y1, y2, y3) * mult;
            } else {
                value += mag[bin];
            }
            first = false;
            if bin == end {
                break;
            }
            bin += 1;
        }
        (value * 0.5).min(255.0) / 255.0
    }

    /// Drops every buffered sample.
    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.write = 0;
        self.filled = 0;
        for channel in 0..2 {
            self.channel_ring[channel].fill(0.0);
            self.channel_write[channel] = 0;
            self.channel_filled[channel] = 0;
        }
    }

    /// Snapshot of the most recent [`WINDOW_SIZE`] samples per channel as a
    /// [`SpectrumFrame`], or `None` until that many samples have accumulated in
    /// every channel.
    ///
    /// Each channel's spectrum is a Hann-windowed 512-point FFT, converted to
    /// decibels and linearly interpolated from 257 bins to [`SPECTRUM_BINS`].
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn frame(&mut self) -> Option<SpectrumFrame> {
        if self.channel_filled[0] < WINDOW_SIZE || self.channel_filled[1] < WINDOW_SIZE {
            return None;
        }

        let mut frame = SpectrumFrame {
            spectrum: [[0.0_f32; SPECTRUM_BINS]; 2],
            waveform: [[0.0_f32; SPECTRUM_BINS]; 2],
        };

        for channel in 0..2 {
            let filled = self.channel_filled[channel];
            let start = (self.channel_write[channel] + SPECTRUM_BINS - filled) % SPECTRUM_BINS;
            for (index, slot) in frame.waveform[channel]
                .iter_mut()
                .skip(SPECTRUM_BINS - filled)
                .enumerate()
            {
                *slot = self.channel_ring[channel][(start + index) % SPECTRUM_BINS];
            }

            let mut input = vec![0.0_f32; WINDOW_SIZE];
            let spectrum_start =
                (self.channel_write[channel] + SPECTRUM_BINS - WINDOW_SIZE) % SPECTRUM_BINS;
            for (index, slot) in input.iter_mut().enumerate() {
                *slot = self.channel_ring[channel][(spectrum_start + index) % SPECTRUM_BINS];
            }

            let mut magnitudes = vec![0.0_f32; WINDOW_SIZE / 2 + 1];
            magnitude_spectrum(&input, &mut magnitudes);
            let reference = WINDOW_SIZE as f32 * 0.25;
            let mut db = Vec::with_capacity(magnitudes.len());
            for magnitude in magnitudes {
                let level = if magnitude <= 0.0 {
                    FRAME_FLOOR_DB
                } else {
                    (20.0 * (magnitude / reference).log10()).max(FRAME_FLOOR_DB)
                };
                db.push(level);
            }

            for (index, slot) in frame.spectrum[channel].iter_mut().enumerate() {
                let position = index as f32 * (db.len() - 1) as f32 / (SPECTRUM_BINS - 1) as f32;
                let low = position.floor() as usize;
                let high = (low + 1).min(db.len() - 1);
                let fraction = position - low as f32;
                *slot = db[low] * (1.0 - fraction) + db[high] * fraction;
            }
        }

        Some(frame)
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
}

/// The semitone warp: `x` semitones above DC, scaled by `bla`.
fn warp(index: usize, bla: f32) -> f32 {
    (2.0f32.powf(index as f32 / 12.0) - 1.0) * bla
}

/// Four-point, third-order Hermite interpolation, as the classic analyser uses
/// to place a fractional bin edge between two magnitudes.
fn hermite(x: f32, y0: f32, y1: f32, y2: f32, y3: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c3 = 1.5 * (y1 - y2) + 0.5 * (y3 - y0);
    let c2 = y0 - y1 + c1 - c3;
    ((c3 * x + c2) * x + c1) * x + c0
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
/// `min(out.len(), n / 2 + 1)` magnitudes, one per bin up to the Nyquist frequency.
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

    let bins = out.len().min(size / 2 + 1);
    for (index, slot) in out.iter_mut().enumerate().take(bins) {
        *slot = re[index].hypot(im[index]);
    }
}

/// Clamps a requested transform size to a usable power of two.
fn clamp_fft_size(requested: usize) -> usize {
    let clamped = requested.clamp(256, 4_096);
    clamped.next_power_of_two().min(4_096)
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
