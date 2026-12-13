/// Zero-allocation anti-clipping soft-knee limiter using a smooth `tanh` curve.
#[derive(Debug, Clone, Copy)]
pub struct SoftLimiter {
    threshold: f32,
    ceiling: f32,
    peak_linear: f32,
    clipped: bool,
}

impl Default for SoftLimiter {
    fn default() -> Self {
        Self::new(0.94, 0.999)
    }
}

impl SoftLimiter {
    #[must_use]
    pub fn new(threshold: f32, ceiling: f32) -> Self {
        let safe_ceiling = if ceiling.is_finite() {
            ceiling.clamp(0.5, 1.0)
        } else {
            0.999
        };
        let safe_threshold = if threshold.is_finite() {
            threshold.clamp(0.1, safe_ceiling - 0.001)
        } else {
            0.94
        };

        Self {
            threshold: safe_threshold,
            ceiling: safe_ceiling,
            peak_linear: 0.0,
            clipped: false,
        }
    }

    #[must_use]
    pub const fn threshold(&self) -> f32 {
        self.threshold
    }

    #[must_use]
    pub const fn ceiling(&self) -> f32 {
        self.ceiling
    }

    #[must_use]
    pub const fn peak_linear(&self) -> f32 {
        self.peak_linear
    }

    #[must_use]
    pub const fn clipped(&self) -> bool {
        self.clipped
    }

    pub fn reset(&mut self) {
        self.peak_linear = 0.0;
        self.clipped = false;
    }

    #[inline]
    pub fn process(&mut self, sample: f32) -> f32 {
        if !sample.is_finite() {
            self.clipped = true;
            return 0.0;
        }

        let abs_in = sample.abs();
        let out = if abs_in <= self.threshold {
            sample
        } else {
            self.clipped = true;
            let headroom = (self.ceiling - self.threshold).max(1e-4);
            let excess = abs_in - self.threshold;
            let shaped = self.threshold + headroom * (excess / headroom).tanh();
            let capped = shaped.min(self.ceiling);
            capped.copysign(sample)
        };

        let abs_out = out.abs();
        if abs_out > self.peak_linear {
            self.peak_linear = abs_out;
        }
        out
    }

    #[inline]
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        (self.process(left), self.process(right))
    }
}
