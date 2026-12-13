use serde::{Deserialize, Serialize};

use crate::biquad::FilterKind;

pub const BAND_COUNT: usize = 10;

pub const BAND_FREQUENCIES: [f32; BAND_COUNT] = [
    45.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 12000.0,
];

pub const BAND_LABELS: [&str; BAND_COUNT] = [
    "45", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "12k",
];

pub const MIN_GAIN_DB: f32 = -15.0;
pub const MAX_GAIN_DB: f32 = 15.0;
pub const MIN_PREAMP_DB: f32 = -15.0;
pub const MAX_PREAMP_DB: f32 = 15.0;
pub const MIN_BALANCE: f32 = -1.0;
pub const MAX_BALANCE: f32 = 1.0;
pub const DEFAULT_Q: f32 = std::f32::consts::SQRT_2;
pub const SHELF_DEFAULT_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
pub const MIN_Q: f32 = 0.1;
pub const MAX_Q: f32 = 18.0;
pub const MIN_FREQ_HZ: f32 = 20.0;
pub const MAX_FREQ_HZ: f32 = 20_000.0;
pub const HPF_MIN_HZ: f32 = 20.0;
pub const HPF_MAX_HZ: f32 = 300.0;
pub const DEFAULT_HPF_FREQ_HZ: f32 = 80.0;
pub const LPF_MIN_HZ: f32 = 4_000.0;
pub const LPF_MAX_HZ: f32 = 20_000.0;
pub const DEFAULT_LPF_FREQ_HZ: f32 = 18_000.0;
pub const MIN_TONE_DB: f32 = -12.0;
pub const MAX_TONE_DB: f32 = 12.0;
pub const MIN_TILT_DB: f32 = -6.0;
pub const MAX_TILT_DB: f32 = 6.0;
pub const TONE_BASS_FREQ_HZ: f32 = 105.0;
pub const TONE_TREBLE_FREQ_HZ: f32 = 6_000.0;
pub const TONE_TILT_FREQ_HZ: f32 = 1_000.0;
pub const TONE_TILT_Q: f32 = 0.5;

pub const DEFAULT_BAND_FILTER_KINDS: [FilterKind; BAND_COUNT] = [
    FilterKind::LowShelf,
    FilterKind::Peaking,
    FilterKind::Peaking,
    FilterKind::Peaking,
    FilterKind::Peaking,
    FilterKind::Peaking,
    FilterKind::Peaking,
    FilterKind::Peaking,
    FilterKind::Peaking,
    FilterKind::HighShelf,
];

pub const DEFAULT_BAND_Q_FACTORS: [f32; BAND_COUNT] = [
    SHELF_DEFAULT_Q,
    DEFAULT_Q,
    DEFAULT_Q,
    DEFAULT_Q,
    DEFAULT_Q,
    DEFAULT_Q,
    DEFAULT_Q,
    DEFAULT_Q,
    DEFAULT_Q,
    SHELF_DEFAULT_Q,
];

pub const DEFAULT_BAND_ENABLED: [bool; BAND_COUNT] = [true; BAND_COUNT];

const fn default_band_frequencies() -> [f32; BAND_COUNT] {
    BAND_FREQUENCIES
}

const fn default_band_filter_kinds() -> [FilterKind; BAND_COUNT] {
    DEFAULT_BAND_FILTER_KINDS
}

const fn default_band_enabled() -> [bool; BAND_COUNT] {
    DEFAULT_BAND_ENABLED
}

const fn default_hpf_freq_hz() -> f32 {
    DEFAULT_HPF_FREQ_HZ
}

const fn default_lpf_freq_hz() -> f32 {
    DEFAULT_LPF_FREQ_HZ
}

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() {
        return 1.0;
    }
    10.0_f32.powf(db / 20.0)
}

#[inline]
pub fn linear_to_db(linear: f32) -> f32 {
    if !linear.is_finite() || linear <= 1e-6 {
        return -120.0;
    }
    20.0 * linear.log10()
}

/// Formats a frequency in Hz into a concise human-readable label (e.g. `45 Hz`, `1.2 kHz`, `12 kHz`).
#[must_use]
pub fn format_freq_label(freq_hz: f32) -> String {
    let safe_freq = sanitize_range(freq_hz, MIN_FREQ_HZ, MAX_FREQ_HZ, 1000.0);
    if safe_freq >= 1000.0 {
        let khz = safe_freq / 1000.0;
        if (khz - khz.round()).abs() < 0.05 {
            format!("{:.0} kHz", khz.round())
        } else {
            format!("{khz:.1} kHz")
        }
    } else {
        format!("{:.0} Hz", safe_freq.round())
    }
}

/// Maps a frequency in Hz (`20..=20_000`) to its nearest equal-temperament musical note (A4 = 440 Hz),
/// e.g. `440.0` -> `"A4"`, `261.63` -> `"C4"`. Returns an empty string for non-finite or out-of-range values.
#[must_use]
pub fn format_musical_note(freq_hz: f32) -> String {
    const NOTE_NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    if !freq_hz.is_finite() || !(MIN_FREQ_HZ..=MAX_FREQ_HZ).contains(&freq_hz) {
        return String::new();
    }
    let midi = (69.0 + 12.0 * (freq_hz / 440.0).log2()).round() as i32;
    let note_idx = midi.rem_euclid(12) as usize;
    let octave = midi.div_euclid(12) - 1;
    format!("{}{octave}", NOTE_NAMES[note_idx])
}

#[inline]
fn sanitize_range(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqParameters {
    pub preamp_db: f32,
    pub gains_db: [f32; BAND_COUNT],
    pub q_factors: [f32; BAND_COUNT],
    #[serde(default = "default_band_frequencies")]
    pub freqs_hz: [f32; BAND_COUNT],
    #[serde(default = "default_band_filter_kinds")]
    pub filter_kinds: [FilterKind; BAND_COUNT],
    #[serde(default = "default_band_enabled")]
    pub band_enabled: [bool; BAND_COUNT],
    #[serde(default)]
    pub hpf_enabled: bool,
    #[serde(default = "default_hpf_freq_hz")]
    pub hpf_freq_hz: f32,
    #[serde(default)]
    pub lpf_enabled: bool,
    #[serde(default = "default_lpf_freq_hz")]
    pub lpf_freq_hz: f32,
    #[serde(default)]
    pub balance: f32,
    #[serde(default)]
    pub tone_bass_db: f32,
    #[serde(default)]
    pub tone_treble_db: f32,
    #[serde(default)]
    pub tone_tilt_db: f32,
    pub enabled: bool,
    pub limiter_enabled: bool,
}

impl Default for EqParameters {
    fn default() -> Self {
        Self::flat()
    }
}

impl EqParameters {
    #[must_use]
    pub fn flat() -> Self {
        Self {
            preamp_db: 0.0,
            gains_db: [0.0; BAND_COUNT],
            q_factors: DEFAULT_BAND_Q_FACTORS,
            freqs_hz: BAND_FREQUENCIES,
            filter_kinds: DEFAULT_BAND_FILTER_KINDS,
            band_enabled: DEFAULT_BAND_ENABLED,
            hpf_enabled: false,
            hpf_freq_hz: DEFAULT_HPF_FREQ_HZ,
            lpf_enabled: false,
            lpf_freq_hz: DEFAULT_LPF_FREQ_HZ,
            balance: 0.0,
            tone_bass_db: 0.0,
            tone_treble_db: 0.0,
            tone_tilt_db: 0.0,
            enabled: true,
            limiter_enabled: true,
        }
    }

    #[must_use]
    pub fn sanitized(&self) -> Self {
        let mut gains_db = [0.0; BAND_COUNT];
        let mut q_factors = DEFAULT_BAND_Q_FACTORS;
        let mut freqs_hz = BAND_FREQUENCIES;
        for i in 0..BAND_COUNT {
            gains_db[i] = sanitize_range(self.gains_db[i], MIN_GAIN_DB, MAX_GAIN_DB, 0.0);
            q_factors[i] =
                sanitize_range(self.q_factors[i], MIN_Q, MAX_Q, DEFAULT_BAND_Q_FACTORS[i]);
            freqs_hz[i] = sanitize_range(
                self.freqs_hz[i],
                MIN_FREQ_HZ,
                MAX_FREQ_HZ,
                BAND_FREQUENCIES[i],
            );
        }

        Self {
            preamp_db: sanitize_range(self.preamp_db, MIN_PREAMP_DB, MAX_PREAMP_DB, 0.0),
            gains_db,
            q_factors,
            freqs_hz,
            filter_kinds: self.filter_kinds,
            band_enabled: self.band_enabled,
            hpf_enabled: self.hpf_enabled,
            hpf_freq_hz: sanitize_range(
                self.hpf_freq_hz,
                HPF_MIN_HZ,
                HPF_MAX_HZ,
                DEFAULT_HPF_FREQ_HZ,
            ),
            lpf_enabled: self.lpf_enabled,
            lpf_freq_hz: sanitize_range(
                self.lpf_freq_hz,
                LPF_MIN_HZ,
                LPF_MAX_HZ,
                DEFAULT_LPF_FREQ_HZ,
            ),
            balance: sanitize_range(self.balance, MIN_BALANCE, MAX_BALANCE, 0.0),
            tone_bass_db: sanitize_range(self.tone_bass_db, MIN_TONE_DB, MAX_TONE_DB, 0.0),
            tone_treble_db: sanitize_range(self.tone_treble_db, MIN_TONE_DB, MAX_TONE_DB, 0.0),
            tone_tilt_db: sanitize_range(self.tone_tilt_db, MIN_TILT_DB, MAX_TILT_DB, 0.0),
            enabled: self.enabled,
            limiter_enabled: self.limiter_enabled,
        }
    }

    pub fn reset_flat(&mut self) {
        self.preamp_db = 0.0;
        self.gains_db = [0.0; BAND_COUNT];
        self.q_factors = DEFAULT_BAND_Q_FACTORS;
        self.freqs_hz = BAND_FREQUENCIES;
        self.filter_kinds = DEFAULT_BAND_FILTER_KINDS;
        self.band_enabled = DEFAULT_BAND_ENABLED;
        self.hpf_enabled = false;
        self.hpf_freq_hz = DEFAULT_HPF_FREQ_HZ;
        self.lpf_enabled = false;
        self.lpf_freq_hz = DEFAULT_LPF_FREQ_HZ;
        self.balance = 0.0;
        self.tone_bass_db = 0.0;
        self.tone_treble_db = 0.0;
        self.tone_tilt_db = 0.0;
    }

    pub fn set_band_gain(&mut self, idx: usize, gain_db: f32) {
        if let Some(slot) = self.gains_db.get_mut(idx) {
            *slot = sanitize_range(gain_db, MIN_GAIN_DB, MAX_GAIN_DB, 0.0);
        }
    }

    pub fn set_band_freq(&mut self, idx: usize, freq_hz: f32) {
        if let Some(slot) = self.freqs_hz.get_mut(idx) {
            *slot = sanitize_range(freq_hz, MIN_FREQ_HZ, MAX_FREQ_HZ, BAND_FREQUENCIES[idx]);
        }
    }

    pub fn set_band_q(&mut self, idx: usize, q: f32) {
        if let Some(slot) = self.q_factors.get_mut(idx) {
            *slot = sanitize_range(q, MIN_Q, MAX_Q, DEFAULT_BAND_Q_FACTORS[idx]);
        }
    }

    pub fn set_band_filter_kind(&mut self, idx: usize, kind: FilterKind) {
        if let Some(slot) = self.filter_kinds.get_mut(idx) {
            *slot = kind;
            let fallback_q = match kind {
                FilterKind::LowShelf
                | FilterKind::HighShelf
                | FilterKind::HighPass
                | FilterKind::LowPass => SHELF_DEFAULT_Q,
                FilterKind::Peaking | FilterKind::Notch => DEFAULT_Q,
            };
            self.q_factors[idx] = sanitize_range(self.q_factors[idx], MIN_Q, MAX_Q, fallback_q);
        }
    }

    pub fn set_band_enabled(&mut self, idx: usize, enabled: bool) {
        if let Some(slot) = self.band_enabled.get_mut(idx) {
            *slot = enabled;
        }
    }

    pub fn reset_band(&mut self, idx: usize) {
        if idx < BAND_COUNT {
            self.gains_db[idx] = 0.0;
            self.freqs_hz[idx] = BAND_FREQUENCIES[idx];
            self.q_factors[idx] = DEFAULT_BAND_Q_FACTORS[idx];
            self.filter_kinds[idx] = DEFAULT_BAND_FILTER_KINDS[idx];
            self.band_enabled[idx] = true;
        }
    }

    pub fn set_hpf(&mut self, enabled: bool, freq_hz: f32) {
        self.hpf_enabled = enabled;
        self.hpf_freq_hz = sanitize_range(freq_hz, HPF_MIN_HZ, HPF_MAX_HZ, DEFAULT_HPF_FREQ_HZ);
    }

    pub fn set_lpf(&mut self, enabled: bool, freq_hz: f32) {
        self.lpf_enabled = enabled;
        self.lpf_freq_hz = sanitize_range(freq_hz, LPF_MIN_HZ, LPF_MAX_HZ, DEFAULT_LPF_FREQ_HZ);
    }

    pub fn set_preamp(&mut self, preamp_db: f32) {
        self.preamp_db = sanitize_range(preamp_db, MIN_PREAMP_DB, MAX_PREAMP_DB, 0.0);
    }

    pub fn set_balance(&mut self, balance: f32) {
        self.balance = sanitize_range(balance, MIN_BALANCE, MAX_BALANCE, 0.0);
    }

    pub fn set_tone_bass(&mut self, db: f32) {
        self.tone_bass_db = sanitize_range(db, MIN_TONE_DB, MAX_TONE_DB, 0.0);
    }

    pub fn set_tone_treble(&mut self, db: f32) {
        self.tone_treble_db = sanitize_range(db, MIN_TONE_DB, MAX_TONE_DB, 0.0);
    }

    pub fn set_tone_tilt(&mut self, db: f32) {
        self.tone_tilt_db = sanitize_range(db, MIN_TILT_DB, MAX_TILT_DB, 0.0);
    }

    pub fn reset_tone(&mut self) {
        self.tone_bass_db = 0.0;
        self.tone_treble_db = 0.0;
        self.tone_tilt_db = 0.0;
    }

    #[must_use]
    pub fn has_active_tone(&self) -> bool {
        self.tone_bass_db.abs() >= 0.05
            || self.tone_treble_db.abs() >= 0.05
            || self.tone_tilt_db.abs() >= 0.05
    }

    /// Computes attenuation-only linear stereo gains `(left_gain, right_gain)` in `[0.0, 1.0]`.
    #[must_use]
    pub fn balance_gains(&self) -> (f32, f32) {
        let b = sanitize_range(self.balance, MIN_BALANCE, MAX_BALANCE, 0.0);
        if b < 0.0 {
            (1.0, (1.0 + b).clamp(0.0, 1.0))
        } else if b > 0.0 {
            ((1.0 - b).clamp(0.0, 1.0), 1.0)
        } else {
            (1.0, 1.0)
        }
    }

    #[must_use]
    pub fn max_positive_gain_db(&self) -> f32 {
        let mut max_gain = 0.0_f32;
        for i in 0..BAND_COUNT {
            if !self.band_enabled[i] || !self.filter_kinds[i].uses_gain() {
                continue;
            }
            let g = self.gains_db[i];
            if g.is_finite() && g > max_gain {
                max_gain = g;
            }
        }
        let tone_bass = if self.tone_bass_db.is_finite() {
            self.tone_bass_db
        } else {
            0.0
        };
        let tone_treble = if self.tone_treble_db.is_finite() {
            self.tone_treble_db
        } else {
            0.0
        };
        let tone_tilt = if self.tone_tilt_db.is_finite() {
            self.tone_tilt_db
        } else {
            0.0
        };
        let tone_low_boost = tone_bass.max(0.0) + (-tone_tilt).max(0.0);
        let tone_high_boost = tone_treble.max(0.0) + tone_tilt.max(0.0);
        let tone_boost = tone_low_boost.max(tone_high_boost);
        (max_gain + tone_boost).min(MAX_GAIN_DB)
    }

    #[must_use]
    pub fn recommended_headroom_preamp_db(&self) -> f32 {
        let peak = self.max_positive_gain_db();
        if peak <= 0.0 {
            0.0
        } else {
            (-peak).clamp(MIN_PREAMP_DB, 0.0)
        }
    }
}
