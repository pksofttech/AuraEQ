use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::params::{BAND_COUNT, BAND_FREQUENCIES};

/// Explicitly labeled DSP test signal generator for unit testing and
/// optional user-selected "DSP Test Signal" preview mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TestSignalKind {
    #[default]
    PinkNoise,
    WhiteNoise,
    MultiTone,
    SineSweep,
}

impl TestSignalKind {
    pub const ALL: [Self; 4] = [
        Self::PinkNoise,
        Self::WhiteNoise,
        Self::MultiTone,
        Self::SineSweep,
    ];
}

#[derive(Debug, Clone)]
pub struct TestSignalGenerator {
    sample_rate: f32,
    kind: TestSignalKind,
    rng_state: u64,
    pink_b: [f32; 7],
    phases: [f32; BAND_COUNT],
    sweep_phase: f32,
    sweep_pos: f32,
}

impl TestSignalGenerator {
    #[must_use]
    pub fn new(sample_rate: f32, kind: TestSignalKind) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate >= 8_000.0 {
            sample_rate
        } else {
            48_000.0
        };
        Self {
            sample_rate: sr,
            kind,
            rng_state: 0xA0AA_E001_5EED_CAFE,
            pink_b: [0.0; 7],
            phases: [0.0; BAND_COUNT],
            sweep_phase: 0.0,
            sweep_pos: 0.0,
        }
    }

    #[must_use]
    pub const fn kind(&self) -> TestSignalKind {
        self.kind
    }

    pub fn set_kind(&mut self, kind: TestSignalKind) {
        self.kind = kind;
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if sample_rate.is_finite() && sample_rate >= 8_000.0 {
            self.sample_rate = sample_rate;
        }
    }

    pub fn reset(&mut self) {
        self.rng_state = 0xA0AA_E001_5EED_CAFE;
        self.pink_b = [0.0; 7];
        self.phases = [0.0; BAND_COUNT];
        self.sweep_phase = 0.0;
        self.sweep_pos = 0.0;
    }

    #[inline]
    fn next_white(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        // Convert top 24 bits to [-1.0, 1.0]
        let unit = ((x >> 40) as u32) as f32 / ((1u32 << 24) as f32);
        unit * 2.0 - 1.0
    }

    #[inline]
    fn next_pink(&mut self) -> f32 {
        // Paul Kellet's refined pink noise filter
        let white = self.next_white();
        self.pink_b[0] = 0.99886 * self.pink_b[0] + white * 0.0555179;
        self.pink_b[1] = 0.99332 * self.pink_b[1] + white * 0.0750759;
        self.pink_b[2] = 0.96900 * self.pink_b[2] + white * 0.153_852;
        self.pink_b[3] = 0.86650 * self.pink_b[3] + white * 0.3104856;
        self.pink_b[4] = 0.55000 * self.pink_b[4] + white * 0.5329522;
        self.pink_b[5] = -0.7616 * self.pink_b[5] - white * 0.0168980;
        let pink = self.pink_b[0]
            + self.pink_b[1]
            + self.pink_b[2]
            + self.pink_b[3]
            + self.pink_b[4]
            + self.pink_b[5]
            + self.pink_b[6]
            + white * 0.5362;
        self.pink_b[6] = white * 0.115926;
        (pink * 0.08).clamp(-0.9, 0.9)
    }

    #[inline]
    fn next_multi_tone(&mut self) -> f32 {
        let mut sum = 0.0_f32;
        let inv_sr = TAU / self.sample_rate;
        for (i, &freq) in BAND_FREQUENCIES.iter().enumerate() {
            let phase = &mut self.phases[i];
            sum += phase.sin();
            *phase += freq * inv_sr;
            if *phase >= TAU {
                *phase -= TAU;
            }
        }
        sum * (0.45 / BAND_COUNT as f32)
    }

    #[inline]
    fn next_sine_sweep(&mut self) -> f32 {
        // 6-second logarithmic sweep from 25 Hz to 18 kHz
        let sweep_duration_sec = 6.0_f32;
        self.sweep_pos += 1.0 / (self.sample_rate * sweep_duration_sec);
        if self.sweep_pos >= 1.0 {
            self.sweep_pos -= 1.0;
        }
        let f_min = 25.0_f32;
        let f_max = 18_000.0_f32;
        let freq = f_min * (f_max / f_min).powf(self.sweep_pos);
        let sample = self.sweep_phase.sin() * 0.5;
        self.sweep_phase += TAU * freq / self.sample_rate;
        if self.sweep_phase >= TAU {
            self.sweep_phase -= TAU;
        }
        sample
    }

    #[inline]
    pub fn next_stereo(&mut self) -> (f32, f32) {
        match self.kind {
            TestSignalKind::PinkNoise => {
                let l = self.next_pink();
                let r = self.next_pink();
                (l, r)
            }
            TestSignalKind::WhiteNoise => {
                let l = self.next_white() * 0.25;
                let r = self.next_white() * 0.25;
                (l, r)
            }
            TestSignalKind::MultiTone => {
                let s = self.next_multi_tone();
                (s, s)
            }
            TestSignalKind::SineSweep => {
                let s = self.next_sine_sweep();
                (s, s)
            }
        }
    }

    pub fn fill_interleaved_stereo(&mut self, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let (l, r) = self.next_stereo();
            frame[0] = l;
            frame[1] = r;
        }
    }
}
