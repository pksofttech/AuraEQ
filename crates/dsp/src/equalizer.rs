use crate::biquad::{BiquadCoeffs, BiquadFilter, FilterKind};
use crate::limiter::SoftLimiter;
use crate::params::{
    BAND_COUNT, DEFAULT_BAND_FILTER_KINDS, EqParameters, SHELF_DEFAULT_Q, TONE_BASS_FREQ_HZ,
    TONE_TILT_FREQ_HZ, TONE_TILT_Q, TONE_TREBLE_FREQ_HZ, db_to_linear, linear_to_db,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterSnapshot {
    pub peak_left_db: f32,
    pub peak_right_db: f32,
    pub rms_left_db: f32,
    pub rms_right_db: f32,
    pub clipped: bool,
    pub headroom_db: f32,
}

impl Default for MeterSnapshot {
    fn default() -> Self {
        Self {
            peak_left_db: -120.0,
            peak_right_db: -120.0,
            rms_left_db: -120.0,
            rms_right_db: -120.0,
            clipped: false,
            headroom_db: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GraphicEqualizer {
    sample_rate: f32,
    params: EqParameters,
    hpf_filters: [BiquadFilter; 2],
    lpf_filters: [BiquadFilter; 2],
    filters: [[BiquadFilter; BAND_COUNT]; 2],
    tone_bass_filters: [BiquadFilter; 2],
    tone_treble_filters: [BiquadFilter; 2],
    tone_tilt_low_filters: [BiquadFilter; 2],
    tone_tilt_high_filters: [BiquadFilter; 2],
    preamp_linear: f32,
    balance_left_gain: f32,
    balance_right_gain: f32,
    limiter: SoftLimiter,
    peak_left: f32,
    peak_right: f32,
    sum_sq_left: f64,
    sum_sq_right: f64,
    rms_frames: u64,
    clipped: bool,
}

impl GraphicEqualizer {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        Self::with_params(sample_rate, EqParameters::flat())
    }

    #[must_use]
    pub fn with_params(sample_rate: f32, params: EqParameters) -> Self {
        let safe_sr = sanitize_sample_rate(sample_rate);
        let mut eq = Self {
            sample_rate: safe_sr,
            params: params.sanitized(),
            hpf_filters: [BiquadFilter::default(); 2],
            lpf_filters: [BiquadFilter::default(); 2],
            filters: [[BiquadFilter::default(); BAND_COUNT]; 2],
            tone_bass_filters: [BiquadFilter::default(); 2],
            tone_treble_filters: [BiquadFilter::default(); 2],
            tone_tilt_low_filters: [BiquadFilter::default(); 2],
            tone_tilt_high_filters: [BiquadFilter::default(); 2],
            preamp_linear: 1.0,
            balance_left_gain: 1.0,
            balance_right_gain: 1.0,
            limiter: SoftLimiter::default(),
            peak_left: 0.0,
            peak_right: 0.0,
            sum_sq_left: 0.0,
            sum_sq_right: 0.0,
            rms_frames: 0,
            clipped: false,
        };
        eq.rebuild_coefficients();
        eq
    }

    #[must_use]
    pub const fn band_filter_kind(index: usize) -> FilterKind {
        if index < BAND_COUNT {
            DEFAULT_BAND_FILTER_KINDS[index]
        } else {
            FilterKind::Peaking
        }
    }

    #[must_use]
    pub const fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    #[must_use]
    pub const fn params(&self) -> &EqParameters {
        &self.params
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let safe_sr = sanitize_sample_rate(sample_rate);
        if (self.sample_rate - safe_sr).abs() > f32::EPSILON {
            self.sample_rate = safe_sr;
            self.rebuild_coefficients();
            self.reset_filter_states();
        }
    }

    pub fn set_params(&mut self, params: EqParameters) {
        self.params = params.sanitized();
        self.rebuild_coefficients();
    }

    pub fn reset_filter_states(&mut self) {
        for filter in &mut self.hpf_filters {
            filter.reset();
        }
        for filter in &mut self.lpf_filters {
            filter.reset();
        }
        for ch in &mut self.filters {
            for filter in ch {
                filter.reset();
            }
        }
        for filter in &mut self.tone_bass_filters {
            filter.reset();
        }
        for filter in &mut self.tone_treble_filters {
            filter.reset();
        }
        for filter in &mut self.tone_tilt_low_filters {
            filter.reset();
        }
        for filter in &mut self.tone_tilt_high_filters {
            filter.reset();
        }
    }

    pub fn reset_meters(&mut self) {
        self.peak_left = 0.0;
        self.peak_right = 0.0;
        self.sum_sq_left = 0.0;
        self.sum_sq_right = 0.0;
        self.rms_frames = 0;
        self.clipped = false;
        self.limiter.reset();
    }

    pub fn reset_all(&mut self) {
        self.reset_filter_states();
        self.reset_meters();
    }

    fn rebuild_coefficients(&mut self) {
        self.preamp_linear = db_to_linear(self.params.preamp_db);
        (self.balance_left_gain, self.balance_right_gain) = self.params.balance_gains();
        let sr = f64::from(self.sample_rate);

        let hpf_coeffs = if self.params.hpf_enabled {
            BiquadCoeffs::high_pass(
                f64::from(self.params.hpf_freq_hz),
                sr,
                f64::from(SHELF_DEFAULT_Q),
            )
        } else {
            BiquadCoeffs::identity()
        };
        self.hpf_filters[0].set_coeffs(hpf_coeffs);
        self.hpf_filters[1].set_coeffs(hpf_coeffs);

        let lpf_coeffs = if self.params.lpf_enabled {
            BiquadCoeffs::low_pass(
                f64::from(self.params.lpf_freq_hz),
                sr,
                f64::from(SHELF_DEFAULT_Q),
            )
        } else {
            BiquadCoeffs::identity()
        };
        self.lpf_filters[0].set_coeffs(lpf_coeffs);
        self.lpf_filters[1].set_coeffs(lpf_coeffs);

        for band_idx in 0..BAND_COUNT {
            let coeffs = if !self.params.band_enabled[band_idx] {
                BiquadCoeffs::identity()
            } else {
                let kind = self.params.filter_kinds[band_idx];
                let freq = f64::from(self.params.freqs_hz[band_idx]);
                let gain = f64::from(self.params.gains_db[band_idx]);
                let q = f64::from(self.params.q_factors[band_idx]);
                BiquadCoeffs::design(kind, freq, sr, gain, q)
            };
            self.filters[0][band_idx].set_coeffs(coeffs);
            self.filters[1][band_idx].set_coeffs(coeffs);
        }

        let tone_bass_coeffs = if self.params.tone_bass_db.abs() >= 0.05 {
            BiquadCoeffs::low_shelf(
                f64::from(TONE_BASS_FREQ_HZ),
                sr,
                f64::from(self.params.tone_bass_db),
                f64::from(SHELF_DEFAULT_Q),
            )
        } else {
            BiquadCoeffs::identity()
        };
        self.tone_bass_filters[0].set_coeffs(tone_bass_coeffs);
        self.tone_bass_filters[1].set_coeffs(tone_bass_coeffs);

        let tone_treble_coeffs = if self.params.tone_treble_db.abs() >= 0.05 {
            BiquadCoeffs::high_shelf(
                f64::from(TONE_TREBLE_FREQ_HZ),
                sr,
                f64::from(self.params.tone_treble_db),
                f64::from(SHELF_DEFAULT_Q),
            )
        } else {
            BiquadCoeffs::identity()
        };
        self.tone_treble_filters[0].set_coeffs(tone_treble_coeffs);
        self.tone_treble_filters[1].set_coeffs(tone_treble_coeffs);

        let (tone_tilt_low_coeffs, tone_tilt_high_coeffs) =
            if self.params.tone_tilt_db.abs() >= 0.05 {
                let tilt_db = f64::from(self.params.tone_tilt_db);
                (
                    BiquadCoeffs::low_shelf(
                        f64::from(TONE_TILT_FREQ_HZ),
                        sr,
                        -tilt_db,
                        f64::from(TONE_TILT_Q),
                    ),
                    BiquadCoeffs::high_shelf(
                        f64::from(TONE_TILT_FREQ_HZ),
                        sr,
                        tilt_db,
                        f64::from(TONE_TILT_Q),
                    ),
                )
            } else {
                (BiquadCoeffs::identity(), BiquadCoeffs::identity())
            };
        self.tone_tilt_low_filters[0].set_coeffs(tone_tilt_low_coeffs);
        self.tone_tilt_low_filters[1].set_coeffs(tone_tilt_low_coeffs);
        self.tone_tilt_high_filters[0].set_coeffs(tone_tilt_high_coeffs);
        self.tone_tilt_high_filters[1].set_coeffs(tone_tilt_high_coeffs);
    }

    /// Processes a stereo sample pair in-place with zero heap allocations or locks.
    #[inline]
    pub fn process_stereo_sample(&mut self, left: f32, right: f32) -> (f32, f32) {
        let in_l = if left.is_finite() { left } else { 0.0 };
        let in_r = if right.is_finite() { right } else { 0.0 };

        if !self.params.enabled {
            self.update_meters(in_l, in_r, false);
            return (in_l, in_r);
        }

        let mut l = in_l * self.preamp_linear * self.balance_left_gain;
        let mut r = in_r * self.preamp_linear * self.balance_right_gain;

        l = self.hpf_filters[0].process(l);
        r = self.hpf_filters[1].process(r);
        l = self.lpf_filters[0].process(l);
        r = self.lpf_filters[1].process(r);

        for band_idx in 0..BAND_COUNT {
            l = self.filters[0][band_idx].process(l);
            r = self.filters[1][band_idx].process(r);
        }

        l = self.tone_bass_filters[0].process(l);
        r = self.tone_bass_filters[1].process(r);
        l = self.tone_treble_filters[0].process(l);
        r = self.tone_treble_filters[1].process(r);
        l = self.tone_tilt_low_filters[0].process(l);
        r = self.tone_tilt_low_filters[1].process(r);
        l = self.tone_tilt_high_filters[0].process(l);
        r = self.tone_tilt_high_filters[1].process(r);

        let mut clip_event = false;
        if self.params.limiter_enabled {
            let prev_clip = self.limiter.clipped();
            let (lim_l, lim_r) = self.limiter.process_stereo(l, r);
            if !prev_clip && self.limiter.clipped() {
                clip_event = true;
            }
            l = lim_l;
            r = lim_r;
        } else if l.abs() > 1.0 || r.abs() > 1.0 {
            clip_event = true;
        }

        self.update_meters(l, r, clip_event);
        (l, r)
    }

    /// Processes an interleaved stereo buffer `[L0, R0, L1, R1, ...]` with zero allocations.
    pub fn process_interleaved_stereo(&mut self, samples: &mut [f32]) {
        for frame in samples.as_chunks_mut::<2>().0 {
            let (out_l, out_r) = self.process_stereo_sample(frame[0], frame[1]);
            frame[0] = out_l;
            frame[1] = out_r;
        }
    }

    #[inline]
    fn update_meters(&mut self, left: f32, right: f32, clip_event: bool) {
        let abs_l = left.abs();
        let abs_r = right.abs();
        if abs_l > self.peak_left {
            self.peak_left = abs_l;
        }
        if abs_r > self.peak_right {
            self.peak_right = abs_r;
        }
        self.sum_sq_left += f64::from(left) * f64::from(left);
        self.sum_sq_right += f64::from(right) * f64::from(right);
        self.rms_frames = self.rms_frames.saturating_add(1);
        if clip_event || abs_l >= 1.0 || abs_r >= 1.0 {
            self.clipped = true;
        }
    }

    #[must_use]
    pub fn meter_snapshot(&self) -> MeterSnapshot {
        let (rms_left, rms_right) = if self.rms_frames > 0 {
            let frames = self.rms_frames as f64;
            (
                (self.sum_sq_left / frames).sqrt() as f32,
                (self.sum_sq_right / frames).sqrt() as f32,
            )
        } else {
            (0.0, 0.0)
        };
        MeterSnapshot {
            peak_left_db: linear_to_db(self.peak_left),
            peak_right_db: linear_to_db(self.peak_right),
            rms_left_db: linear_to_db(rms_left),
            rms_right_db: linear_to_db(rms_right),
            clipped: self.clipped || self.limiter.clipped(),
            headroom_db: self.params.recommended_headroom_preamp_db(),
        }
    }

    /// Returns the combined EQ magnitude response in dB at `freq_hz`.
    /// Returns `0.0` when bypassed (`params.enabled == false`).
    #[must_use]
    pub fn frequency_response_db(&self, freq_hz: f32) -> f32 {
        if !self.params.enabled || !freq_hz.is_finite() || freq_hz <= 0.0 {
            return 0.0;
        }

        let freq = f64::from(freq_hz);
        let sr = f64::from(self.sample_rate);
        let mut total_db = f64::from(self.params.preamp_db);
        total_db += self.hpf_filters[0].coeffs().magnitude_response_db(freq, sr);
        total_db += self.lpf_filters[0].coeffs().magnitude_response_db(freq, sr);

        for band_idx in 0..BAND_COUNT {
            total_db += self.filters[0][band_idx]
                .coeffs()
                .magnitude_response_db(freq, sr);
        }

        total_db += self.tone_bass_filters[0]
            .coeffs()
            .magnitude_response_db(freq, sr);
        total_db += self.tone_treble_filters[0]
            .coeffs()
            .magnitude_response_db(freq, sr);
        total_db += self.tone_tilt_low_filters[0]
            .coeffs()
            .magnitude_response_db(freq, sr);
        total_db += self.tone_tilt_high_filters[0]
            .coeffs()
            .magnitude_response_db(freq, sr);

        if total_db.is_finite() {
            total_db as f32
        } else {
            0.0
        }
    }

    /// Returns the combined Master Tone (`Bass`, `Treble`, `Tilt`) magnitude response in dB at `freq_hz`.
    /// Returns `0.0` when EQ is bypassed or `freq_hz` is invalid.
    #[must_use]
    pub fn tone_frequency_response_db(&self, freq_hz: f32) -> f32 {
        if !self.params.enabled || !freq_hz.is_finite() || freq_hz <= 0.0 {
            return 0.0;
        }

        let freq = f64::from(freq_hz);
        let sr = f64::from(self.sample_rate);
        let total_db = self.tone_bass_filters[0]
            .coeffs()
            .magnitude_response_db(freq, sr)
            + self.tone_treble_filters[0]
                .coeffs()
                .magnitude_response_db(freq, sr)
            + self.tone_tilt_low_filters[0]
                .coeffs()
                .magnitude_response_db(freq, sr)
            + self.tone_tilt_high_filters[0]
                .coeffs()
                .magnitude_response_db(freq, sr);

        if total_db.is_finite() {
            total_db as f32
        } else {
            0.0
        }
    }

    /// Evaluates logarithmically spaced `(freq_hz, response_db)` points for the Master Tone contour.
    #[must_use]
    pub fn sample_tone_curve(
        &self,
        num_points: usize,
        min_hz: f32,
        max_hz: f32,
    ) -> Vec<(f32, f32)> {
        if num_points == 0 {
            return Vec::new();
        }
        let safe_min = min_hz.max(10.0);
        let safe_max = max_hz.max(safe_min + 1.0);
        if num_points == 1 {
            return vec![(safe_min, self.tone_frequency_response_db(safe_min))];
        }

        let log_min = safe_min.ln();
        let log_max = safe_max.ln();
        let denom = (num_points - 1) as f32;

        let mut points = Vec::with_capacity(num_points);
        for i in 0..num_points {
            let t = i as f32 / denom;
            let freq = (log_min + t * (log_max - log_min)).exp();
            points.push((freq, self.tone_frequency_response_db(freq)));
        }
        points
    }

    /// Returns a single band's magnitude response in dB at `freq_hz`.
    /// Returns `0.0` when EQ is bypassed, `band_idx` is out of range, or the band is disabled.
    #[must_use]
    pub fn band_frequency_response_db(&self, band_idx: usize, freq_hz: f32) -> f32 {
        if !self.params.enabled
            || band_idx >= BAND_COUNT
            || !self.params.band_enabled[band_idx]
            || !freq_hz.is_finite()
            || freq_hz <= 0.0
        {
            return 0.0;
        }

        let db = self.filters[0][band_idx]
            .coeffs()
            .magnitude_response_db(f64::from(freq_hz), f64::from(self.sample_rate));
        if db.is_finite() { db as f32 } else { 0.0 }
    }

    /// Evaluates logarithmically spaced `(freq_hz, response_db)` points for a single band.
    #[must_use]
    pub fn sample_band_curve(
        &self,
        band_idx: usize,
        num_points: usize,
        min_hz: f32,
        max_hz: f32,
    ) -> Vec<(f32, f32)> {
        if num_points == 0 {
            return Vec::new();
        }
        let safe_min = min_hz.max(10.0);
        let safe_max = max_hz.max(safe_min + 1.0);
        if num_points == 1 {
            return vec![(
                safe_min,
                self.band_frequency_response_db(band_idx, safe_min),
            )];
        }

        let log_min = safe_min.ln();
        let log_max = safe_max.ln();
        let denom = (num_points - 1) as f32;

        let mut points = Vec::with_capacity(num_points);
        for i in 0..num_points {
            let t = i as f32 / denom;
            let freq = (log_min + t * (log_max - log_min)).exp();
            points.push((freq, self.band_frequency_response_db(band_idx, freq)));
        }
        points
    }

    /// Evaluates logarithmically spaced `(freq_hz, response_db)` points for GUI curve rendering.
    #[must_use]
    pub fn sample_frequency_curve(
        &self,
        num_points: usize,
        min_hz: f32,
        max_hz: f32,
    ) -> Vec<(f32, f32)> {
        if num_points == 0 {
            return Vec::new();
        }
        let safe_min = min_hz.max(10.0);
        let safe_max = max_hz.max(safe_min + 1.0);
        if num_points == 1 {
            return vec![(safe_min, self.frequency_response_db(safe_min))];
        }

        let log_min = safe_min.ln();
        let log_max = safe_max.ln();
        let denom = (num_points - 1) as f32;

        let mut points = Vec::with_capacity(num_points);
        for i in 0..num_points {
            let t = i as f32 / denom;
            let freq = (log_min + t * (log_max - log_min)).exp();
            points.push((freq, self.frequency_response_db(freq)));
        }
        points
    }
}

fn sanitize_sample_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && (8_000.0..=384_000.0).contains(&sample_rate) {
        sample_rate
    } else {
        48_000.0
    }
}
