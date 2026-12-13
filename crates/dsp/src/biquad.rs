use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FilterKind {
    LowShelf,
    #[default]
    Peaking,
    HighShelf,
    HighPass,
    LowPass,
    Notch,
}

impl FilterKind {
    #[must_use]
    pub const fn uses_gain(self) -> bool {
        matches!(self, Self::LowShelf | Self::Peaking | Self::HighShelf)
    }

    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::LowShelf => "LS",
            Self::Peaking => "PK",
            Self::HighShelf => "HS",
            Self::HighPass => "HPF",
            Self::LowPass => "LPF",
            Self::Notch => "NOTCH",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for BiquadCoeffs {
    fn default() -> Self {
        Self::identity()
    }
}

impl BiquadCoeffs {
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    #[must_use]
    pub fn design(kind: FilterKind, freq_hz: f64, sample_rate: f64, gain_db: f64, q: f64) -> Self {
        match kind {
            FilterKind::LowShelf => Self::low_shelf(freq_hz, sample_rate, gain_db, q),
            FilterKind::Peaking => Self::peaking(freq_hz, sample_rate, gain_db, q),
            FilterKind::HighShelf => Self::high_shelf(freq_hz, sample_rate, gain_db, q),
            FilterKind::HighPass => Self::high_pass(freq_hz, sample_rate, q),
            FilterKind::LowPass => Self::low_pass(freq_hz, sample_rate, q),
            FilterKind::Notch => Self::notch(freq_hz, sample_rate, q),
        }
    }

    #[must_use]
    pub fn low_shelf(freq_hz: f64, sample_rate: f64, gain_db: f64, q: f64) -> Self {
        let Some((omega, sin_w, cos_w, a_amp, alpha)) =
            prepare_rbj(freq_hz, sample_rate, gain_db, q)
        else {
            return Self::identity();
        };
        let _ = omega;
        let _ = sin_w;
        let two_sqrt_a_alpha = 2.0 * a_amp.sqrt() * alpha;

        let b0 = a_amp * ((a_amp + 1.0) - (a_amp - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = 2.0 * a_amp * ((a_amp - 1.0) - (a_amp + 1.0) * cos_w);
        let b2 = a_amp * ((a_amp + 1.0) - (a_amp - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a_amp + 1.0) + (a_amp - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a_amp - 1.0) + (a_amp + 1.0) * cos_w);
        let a2 = (a_amp + 1.0) + (a_amp - 1.0) * cos_w - two_sqrt_a_alpha;

        normalize(b0, b1, b2, a0, a1, a2)
    }

    #[must_use]
    pub fn peaking(freq_hz: f64, sample_rate: f64, gain_db: f64, q: f64) -> Self {
        let Some((omega, sin_w, cos_w, a_amp, alpha)) =
            prepare_rbj(freq_hz, sample_rate, gain_db, q)
        else {
            return Self::identity();
        };
        let _ = omega;
        let _ = sin_w;

        let b0 = 1.0 + alpha * a_amp;
        let b1 = -2.0 * cos_w;
        let b2 = 1.0 - alpha * a_amp;
        let a0 = 1.0 + alpha / a_amp;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha / a_amp;

        normalize(b0, b1, b2, a0, a1, a2)
    }

    #[must_use]
    pub fn high_shelf(freq_hz: f64, sample_rate: f64, gain_db: f64, q: f64) -> Self {
        let Some((omega, sin_w, cos_w, a_amp, alpha)) =
            prepare_rbj(freq_hz, sample_rate, gain_db, q)
        else {
            return Self::identity();
        };
        let _ = omega;
        let _ = sin_w;
        let two_sqrt_a_alpha = 2.0 * a_amp.sqrt() * alpha;

        let b0 = a_amp * ((a_amp + 1.0) + (a_amp - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = -2.0 * a_amp * ((a_amp - 1.0) + (a_amp + 1.0) * cos_w);
        let b2 = a_amp * ((a_amp + 1.0) + (a_amp - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a_amp + 1.0) - (a_amp - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a_amp - 1.0) - (a_amp + 1.0) * cos_w);
        let a2 = (a_amp + 1.0) - (a_amp - 1.0) * cos_w - two_sqrt_a_alpha;

        normalize(b0, b1, b2, a0, a1, a2)
    }

    #[must_use]
    pub fn high_pass(freq_hz: f64, sample_rate: f64, q: f64) -> Self {
        let Some((_sin_w, cos_w, alpha)) = prepare_rbj_filter(freq_hz, sample_rate, q) else {
            return Self::identity();
        };

        let b0 = (1.0 + cos_w) * 0.5;
        let b1 = -(1.0 + cos_w);
        let b2 = (1.0 + cos_w) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha;

        normalize(b0, b1, b2, a0, a1, a2)
    }

    #[must_use]
    pub fn low_pass(freq_hz: f64, sample_rate: f64, q: f64) -> Self {
        let Some((_sin_w, cos_w, alpha)) = prepare_rbj_filter(freq_hz, sample_rate, q) else {
            return Self::identity();
        };

        let b0 = (1.0 - cos_w) * 0.5;
        let b1 = 1.0 - cos_w;
        let b2 = (1.0 - cos_w) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha;

        normalize(b0, b1, b2, a0, a1, a2)
    }

    #[must_use]
    pub fn notch(freq_hz: f64, sample_rate: f64, q: f64) -> Self {
        let Some((_sin_w, cos_w, alpha)) = prepare_rbj_filter(freq_hz, sample_rate, q) else {
            return Self::identity();
        };

        let b0 = 1.0;
        let b1 = -2.0 * cos_w;
        let b2 = 1.0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha;

        normalize(b0, b1, b2, a0, a1, a2)
    }

    /// Evaluates the exact magnitude response in dB at `freq_hz` for `sample_rate`
    /// using H(z) = (b0 + b1*z^-1 + b2*z^-2) / (1 + a1*z^-1 + a2*z^-2) with z^-1 = e^(-j*w).
    #[must_use]
    pub fn magnitude_response_db(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        if !freq_hz.is_finite() || !sample_rate.is_finite() || sample_rate <= 0.0 || freq_hz <= 0.0
        {
            return 0.0;
        }
        let clamped_freq = freq_hz.min(sample_rate * 0.499);
        let omega = 2.0 * PI * clamped_freq / sample_rate;
        let cos1 = omega.cos();
        let sin1 = -omega.sin();
        let cos2 = (2.0 * omega).cos();
        let sin2 = -(2.0 * omega).sin();

        let num_re = self.b0 + self.b1 * cos1 + self.b2 * cos2;
        let num_im = self.b1 * sin1 + self.b2 * sin2;

        let den_re = 1.0 + self.a1 * cos1 + self.a2 * cos2;
        let den_im = self.a1 * sin1 + self.a2 * sin2;

        let num_sq = num_re * num_re + num_im * num_im;
        let den_sq = (den_re * den_re + den_im * den_im).max(1e-30);
        let mag_sq = (num_sq / den_sq).max(1e-30);

        10.0 * mag_sq.log10()
    }
}

fn prepare_rbj(
    freq_hz: f64,
    sample_rate: f64,
    gain_db: f64,
    q: f64,
) -> Option<(f64, f64, f64, f64, f64)> {
    if !freq_hz.is_finite()
        || !sample_rate.is_finite()
        || !gain_db.is_finite()
        || !q.is_finite()
        || sample_rate <= 100.0
        || gain_db.abs() < 1e-6
    {
        return None;
    }

    let max_freq = (sample_rate * 0.48).max(10.0);
    let safe_freq = freq_hz.clamp(10.0, max_freq);
    let safe_q = q.clamp(0.1, 18.0);
    let safe_gain = gain_db.clamp(-24.0, 24.0);

    let a_amp = 10.0_f64.powf(safe_gain / 40.0);
    let omega = 2.0 * PI * safe_freq / sample_rate;
    let sin_w = omega.sin();
    let cos_w = omega.cos();
    let alpha = sin_w / (2.0 * safe_q);

    Some((omega, sin_w, cos_w, a_amp, alpha))
}

fn prepare_rbj_filter(freq_hz: f64, sample_rate: f64, q: f64) -> Option<(f64, f64, f64)> {
    if !freq_hz.is_finite() || !sample_rate.is_finite() || !q.is_finite() || sample_rate <= 100.0 {
        return None;
    }

    let max_freq = (sample_rate * 0.48).max(10.0);
    let safe_freq = freq_hz.clamp(10.0, max_freq);
    let safe_q = q.clamp(0.1, 18.0);

    let omega = 2.0 * PI * safe_freq / sample_rate;
    let sin_w = omega.sin();
    let cos_w = omega.cos();
    let alpha = sin_w / (2.0 * safe_q);

    Some((sin_w, cos_w, alpha))
}

fn normalize(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> BiquadCoeffs {
    if !a0.is_finite() || a0.abs() < 1e-18 {
        return BiquadCoeffs::identity();
    }
    let inv_a0 = 1.0 / a0;
    let coeffs = BiquadCoeffs {
        b0: b0 * inv_a0,
        b1: b1 * inv_a0,
        b2: b2 * inv_a0,
        a1: a1 * inv_a0,
        a2: a2 * inv_a0,
    };

    if coeffs.b0.is_finite()
        && coeffs.b1.is_finite()
        && coeffs.b2.is_finite()
        && coeffs.a1.is_finite()
        && coeffs.a2.is_finite()
    {
        coeffs
    } else {
        BiquadCoeffs::identity()
    }
}

#[inline]
fn flush_denormal(v: f64) -> f64 {
    if !v.is_finite() || v.abs() < 1e-24 {
        0.0
    } else {
        v
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BiquadFilter {
    coeffs: BiquadCoeffs,
    z1: f64,
    z2: f64,
}

impl BiquadFilter {
    #[must_use]
    pub const fn new(coeffs: BiquadCoeffs) -> Self {
        Self {
            coeffs,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub fn set_coeffs(&mut self, coeffs: BiquadCoeffs) {
        self.coeffs = coeffs;
    }

    #[must_use]
    pub const fn coeffs(&self) -> BiquadCoeffs {
        self.coeffs
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Processes a single audio sample using Transposed Direct Form II in f64 precision.
    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let x = if input.is_finite() {
            f64::from(input)
        } else {
            0.0
        };

        let y = self.coeffs.b0 * x + self.z1;
        let next_z1 = self.coeffs.b1 * x - self.coeffs.a1 * y + self.z2;
        let next_z2 = self.coeffs.b2 * x - self.coeffs.a2 * y;

        self.z1 = flush_denormal(next_z1);
        self.z2 = flush_denormal(next_z2);

        if y.is_finite() { y as f32 } else { 0.0 }
    }
}
