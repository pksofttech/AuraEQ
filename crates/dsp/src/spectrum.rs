use std::f32::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

pub const DEFAULT_FFT_SIZE: usize = 2048;
pub const SPECTRUM_BANDS: usize = 64;
pub const MIN_SPECTRUM_HZ: f32 = 20.0;
pub const MAX_SPECTRUM_HZ: f32 = 20_000.0;
pub const MIN_SPECTRUM_DB: f32 = -90.0;
pub const MAX_SPECTRUM_DB: f32 = 0.0;

pub struct SpectrumAnalyzer {
    fft: Arc<dyn Fft<f32>>,
    fft_size: usize,
    window: Vec<f32>,
    window_sum: f32,
    buffer: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    ring: Vec<f32>,
    write_pos: usize,
    band_frequencies: Vec<f32>,
    band_edges: Vec<(f32, f32)>,
    bands_db: Vec<f32>,
    peak_hold_db: Vec<f32>,
    peak_decay_db: f32,
    smoothing: f32,
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumAnalyzer {
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(DEFAULT_FFT_SIZE, SPECTRUM_BANDS)
    }

    #[must_use]
    pub fn with_config(fft_size: usize, band_count: usize) -> Self {
        let size = fft_size.max(256).next_power_of_two();
        let bands = band_count.clamp(8, 256);

        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(size);
        let scratch_len = fft.get_inplace_scratch_len();

        let mut window = Vec::with_capacity(size);
        let mut window_sum = 0.0_f32;
        let denom = (size - 1) as f32;
        for i in 0..size {
            let w = 0.5 * (1.0 - (2.0 * PI * i as f32 / denom).cos());
            window.push(w);
            window_sum += w;
        }

        let log_min = MIN_SPECTRUM_HZ.ln();
        let log_max = MAX_SPECTRUM_HZ.ln();
        let mut band_frequencies = Vec::with_capacity(bands);
        let mut band_edges = Vec::with_capacity(bands);
        for b in 0..bands {
            let t0 = b as f32 / bands as f32;
            let t1 = (b + 1) as f32 / bands as f32;
            let tc = (b as f32 + 0.5) / bands as f32;
            let f_lo = (log_min + t0 * (log_max - log_min)).exp();
            let f_hi = (log_min + t1 * (log_max - log_min)).exp();
            let f_center = (log_min + tc * (log_max - log_min)).exp();
            band_frequencies.push(f_center);
            band_edges.push((f_lo, f_hi));
        }

        Self {
            fft,
            fft_size: size,
            window,
            window_sum: window_sum.max(1.0),
            buffer: vec![Complex::new(0.0, 0.0); size],
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            ring: vec![0.0; size],
            write_pos: 0,
            band_frequencies,
            band_edges,
            bands_db: vec![MIN_SPECTRUM_DB; bands],
            peak_hold_db: vec![MIN_SPECTRUM_DB; bands],
            peak_decay_db: 0.35,
            smoothing: 0.65,
        }
    }

    pub fn set_smoothing(&mut self, smoothing: f32) {
        if smoothing.is_finite() {
            self.smoothing = smoothing.clamp(0.0, 0.95);
        }
    }

    pub fn set_peak_decay(&mut self, decay_db: f32) {
        if decay_db.is_finite() {
            self.peak_decay_db = decay_db.clamp(0.0, 12.0);
        }
    }

    #[must_use]
    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    #[must_use]
    pub fn band_frequencies(&self) -> &[f32] {
        &self.band_frequencies
    }

    #[must_use]
    pub fn bands_db(&self) -> &[f32] {
        &self.bands_db
    }

    #[must_use]
    pub fn peak_hold_db(&self) -> &[f32] {
        &self.peak_hold_db
    }

    pub fn reset_peak_hold(&mut self) {
        self.peak_hold_db.fill(MIN_SPECTRUM_DB);
    }

    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.write_pos = 0;
        self.bands_db.fill(MIN_SPECTRUM_DB);
        self.peak_hold_db.fill(MIN_SPECTRUM_DB);
    }

    /// Pushes mono audio samples into the internal ring buffer with zero heap allocations.
    pub fn push_samples(&mut self, mono_samples: &[f32]) {
        let len = self.ring.len();
        for &s in mono_samples {
            self.ring[self.write_pos] = if s.is_finite() { s } else { 0.0 };
            self.write_pos += 1;
            if self.write_pos >= len {
                self.write_pos = 0;
            }
        }
    }

    /// Computes smoothed 64-band log-spaced spectrum levels in dBFS (`[-90.0, 0.0]`)
    /// completely in-place with zero heap allocations.
    pub fn compute_bands(&mut self, sample_rate: f32) -> &[f32] {
        let sr = if sample_rate.is_finite() && sample_rate > 1_000.0 {
            sample_rate
        } else {
            48_000.0
        };

        let n = self.fft_size;
        let mut read_idx = self.write_pos;
        for i in 0..n {
            let sample = self.ring[read_idx];
            self.buffer[i] = Complex::new(sample * self.window[i], 0.0);
            read_idx += 1;
            if read_idx >= n {
                read_idx = 0;
            }
        }

        self.fft
            .process_with_scratch(&mut self.buffer, &mut self.scratch);

        let nyquist_bin = n / 2;
        let bin_hz = sr / n as f32;
        // Coherent gain compensation for single-sided real FFT spectrum:
        // a 1.0 amplitude sine wave has magnitude window_sum / 2 at its bin.
        let norm_scale = 2.0 / self.window_sum;
        let alpha = self.smoothing;

        for (band_idx, &(f_lo, f_hi)) in self.band_edges.iter().enumerate() {
            let mut bin_lo = (f_lo / bin_hz).floor() as usize;
            let mut bin_hi = (f_hi / bin_hz).ceil() as usize;
            bin_lo = bin_lo.clamp(1, nyquist_bin);
            bin_hi = bin_hi.clamp(bin_lo, nyquist_bin);

            let mut max_mag = 0.0_f32;
            for bin in bin_lo..=bin_hi {
                let c = self.buffer[bin];
                let mag = (c.re * c.re + c.im * c.im).sqrt() * norm_scale;
                if mag > max_mag {
                    max_mag = mag;
                }
            }

            let db = if max_mag <= 1e-6 {
                MIN_SPECTRUM_DB
            } else {
                (20.0 * max_mag.log10()).clamp(MIN_SPECTRUM_DB, MAX_SPECTRUM_DB)
            };

            let prev = self.bands_db[band_idx];
            let current =
                (prev * alpha + db * (1.0 - alpha)).clamp(MIN_SPECTRUM_DB, MAX_SPECTRUM_DB);
            self.bands_db[band_idx] = current;

            let prev_peak = self.peak_hold_db[band_idx];
            self.peak_hold_db[band_idx] = if current >= prev_peak {
                current
            } else {
                (prev_peak - self.peak_decay_db)
                    .max(current)
                    .clamp(MIN_SPECTRUM_DB, MAX_SPECTRUM_DB)
            };
        }

        &self.bands_db
    }
}
