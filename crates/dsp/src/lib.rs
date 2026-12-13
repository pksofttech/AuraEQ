pub mod biquad;
pub mod equalizer;
pub mod limiter;
pub mod params;
pub mod signal;
pub mod spectrum;

pub use biquad::{BiquadCoeffs, BiquadFilter, FilterKind};
pub use equalizer::{GraphicEqualizer, MeterSnapshot};
pub use limiter::SoftLimiter;
pub use params::{
    BAND_COUNT, BAND_FREQUENCIES, BAND_LABELS, DEFAULT_BAND_ENABLED, DEFAULT_BAND_FILTER_KINDS,
    DEFAULT_BAND_Q_FACTORS, DEFAULT_HPF_FREQ_HZ, DEFAULT_LPF_FREQ_HZ, DEFAULT_Q, EqParameters,
    HPF_MAX_HZ, HPF_MIN_HZ, LPF_MAX_HZ, LPF_MIN_HZ, MAX_FREQ_HZ, MAX_GAIN_DB, MAX_PREAMP_DB, MAX_Q,
    MIN_FREQ_HZ, MIN_GAIN_DB, MIN_PREAMP_DB, MIN_Q, SHELF_DEFAULT_Q, db_to_linear,
    format_freq_label, linear_to_db,
};
pub use signal::{TestSignalGenerator, TestSignalKind};
pub use spectrum::{
    DEFAULT_FFT_SIZE, MAX_SPECTRUM_DB, MAX_SPECTRUM_HZ, MIN_SPECTRUM_DB, MIN_SPECTRUM_HZ,
    SPECTRUM_BANDS, SpectrumAnalyzer,
};

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn measure_sine_gain_db(eq: &mut GraphicEqualizer, freq_hz: f32, sample_rate: f32) -> f32 {
        let warmup = 4096;
        let measure = 8192;
        let amp = 0.25_f32;
        let mut in_sq = 0.0_f64;
        let mut out_sq = 0.0_f64;

        for n in 0..(warmup + measure) {
            let x = amp * (TAU * freq_hz * n as f32 / sample_rate).sin();
            let (y, _) = eq.process_stereo_sample(x, x);
            if n >= warmup {
                in_sq += f64::from(x) * f64::from(x);
                out_sq += f64::from(y) * f64::from(y);
            }
        }
        let rms_in = (in_sq / measure as f64).sqrt();
        let rms_out = (out_sq / measure as f64).sqrt();
        (20.0 * (rms_out / rms_in).log10()) as f32
    }

    #[test]
    fn flat_eq_preserves_unity_gain() {
        let sr = 48_000.0;
        let mut eq = GraphicEqualizer::new(sr);
        for &freq in &BAND_FREQUENCIES {
            assert!(
                eq.frequency_response_db(freq).abs() < 1e-4,
                "expected 0 dB response at {freq} Hz"
            );
            let measured = measure_sine_gain_db(&mut eq, freq, sr);
            assert!(
                measured.abs() < 0.05,
                "expected unity gain at {freq} Hz, got {measured} dB"
            );
        }
    }

    #[test]
    fn boost_and_cut_accuracy_at_1khz() {
        let sr = 48_000.0;
        let mut params = EqParameters::flat();
        params.set_band_gain(5, 6.0); // 1000 Hz
        let mut eq = GraphicEqualizer::with_params(sr, params);

        let curve_db = eq.frequency_response_db(1000.0);
        assert!(
            (curve_db - 6.0).abs() < 0.05,
            "analytic 1 kHz curve expected ~6 dB, got {curve_db}"
        );

        let measured_db = measure_sine_gain_db(&mut eq, 1000.0, sr);
        assert!(
            (measured_db - 6.0).abs() < 0.15,
            "measured 1 kHz sine boost expected ~6 dB, got {measured_db}"
        );

        let mut cut_params = EqParameters::flat();
        cut_params.set_band_gain(5, -6.0);
        eq.set_params(cut_params);
        eq.reset_all();
        let measured_cut = measure_sine_gain_db(&mut eq, 1000.0, sr);
        assert!(
            (measured_cut + 6.0).abs() < 0.15,
            "measured 1 kHz sine cut expected ~-6 dB, got {measured_cut}"
        );
    }

    #[test]
    fn default_outer_shelves_and_middle_peaking_bands_achieve_expected_gain() {
        assert_eq!(GraphicEqualizer::band_filter_kind(0), FilterKind::LowShelf);
        assert_eq!(GraphicEqualizer::band_filter_kind(9), FilterKind::HighShelf);
        for band_idx in 1..(BAND_COUNT - 1) {
            assert_eq!(
                GraphicEqualizer::band_filter_kind(band_idx),
                FilterKind::Peaking,
                "middle band {band_idx} should default to FilterKind::Peaking"
            );
        }

        let sr = 48_000.0;
        let mut params = EqParameters::flat();
        assert_eq!(params.freqs_hz[0], 45.0);
        assert_eq!(params.freqs_hz[9], 12_000.0);
        params.set_band_gain(0, 10.0); // LowShelf @ 45 Hz
        let eq = GraphicEqualizer::with_params(sr, params);

        let sub_bass_25_db = eq.frequency_response_db(25.0);
        let sub_bass_31_db = eq.frequency_response_db(31.0);
        assert!(
            sub_bass_25_db >= 7.5 && sub_bass_31_db >= 7.5,
            "LowShelf @ 45 Hz (+10 dB) should boost 25-31 Hz >= +7.5 dB, got 25Hz={sub_bass_25_db}, 31Hz={sub_bass_31_db}"
        );

        let mut air_params = EqParameters::flat();
        air_params.set_band_gain(9, 10.0); // HighShelf @ 12 kHz
        let eq_air = GraphicEqualizer::with_params(sr, air_params);
        let air_16k_db = eq_air.frequency_response_db(16_000.0);
        let air_18k_db = eq_air.frequency_response_db(18_000.0);
        assert!(
            air_16k_db >= 8.5 && air_18k_db >= 8.5,
            "HighShelf @ 12 kHz (+10 dB) should boost 16-18 kHz >= +8.5 dB, got 16kHz={air_16k_db}, 18kHz={air_18k_db}"
        );
    }

    #[test]
    fn high_pass_low_pass_and_notch_filters_work_independently_of_gain() {
        let sr = 48_000.0_f64;

        let hpf = BiquadCoeffs::design(
            FilterKind::HighPass,
            100.0,
            sr,
            0.0,
            f64::from(SHELF_DEFAULT_Q),
        );
        assert!(
            hpf.magnitude_response_db(25.0, sr) < -18.0,
            "HPF @ 100 Hz should strongly attenuate 25 Hz"
        );
        assert!(
            (hpf.magnitude_response_db(100.0, sr) + 3.01).abs() < 0.25,
            "Butterworth HPF should be ~-3 dB at cutoff"
        );
        assert!(
            hpf.magnitude_response_db(2000.0, sr).abs() < 0.1,
            "HPF @ 100 Hz should pass 2 kHz near 0 dB"
        );

        let lpf = BiquadCoeffs::design(
            FilterKind::LowPass,
            4000.0,
            sr,
            0.0,
            f64::from(SHELF_DEFAULT_Q),
        );
        assert!(
            lpf.magnitude_response_db(16_000.0, sr) < -18.0,
            "LPF @ 4 kHz should strongly attenuate 16 kHz"
        );
        assert!(
            (lpf.magnitude_response_db(4000.0, sr) + 3.01).abs() < 0.25,
            "Butterworth LPF should be ~-3 dB at cutoff"
        );
        assert!(
            lpf.magnitude_response_db(200.0, sr).abs() < 0.1,
            "LPF @ 4 kHz should pass 200 Hz near 0 dB"
        );

        let notch = BiquadCoeffs::design(FilterKind::Notch, 1000.0, sr, 0.0, 4.0);
        assert!(
            notch.magnitude_response_db(1000.0, sr) < -40.0,
            "Notch @ 1 kHz should deeply attenuate 1 kHz"
        );
        assert!(
            notch.magnitude_response_db(200.0, sr).abs() < 0.2,
            "Notch @ 1 kHz should leave 200 Hz near 0 dB"
        );
        assert!(
            notch.magnitude_response_db(5000.0, sr).abs() < 0.2,
            "Notch @ 1 kHz should leave 5 kHz near 0 dB"
        );
    }

    #[test]
    fn dedicated_hpf_and_lpf_attenuate_out_of_band_frequencies() {
        let sr = 48_000.0;
        let mut params = EqParameters::flat();
        params.set_hpf(true, 100.0);
        params.set_lpf(true, 8000.0);

        let mut eq = GraphicEqualizer::with_params(sr, params);
        assert!(
            eq.frequency_response_db(25.0) < -18.0,
            "dedicated HPF @ 100 Hz should attenuate 25 Hz"
        );
        assert!(
            eq.frequency_response_db(16_000.0) < -10.0,
            "dedicated LPF @ 8 kHz should attenuate 16 kHz"
        );
        assert!(
            eq.frequency_response_db(1000.0).abs() < 0.2,
            "passband at 1 kHz should remain flat"
        );

        let measured_low = measure_sine_gain_db(&mut eq, 30.0, sr);
        assert!(
            measured_low < -12.0,
            "measured 30 Hz sine should be strongly attenuated by HPF, got {measured_low} dB"
        );
    }

    #[test]
    fn per_band_disable_bypasses_only_disabled_band() {
        let sr = 48_000.0;
        let mut params = EqParameters::flat();
        params.set_band_gain(5, 8.0); // 1 kHz
        params.set_band_gain(7, 6.0); // 4 kHz
        params.set_band_enabled(5, false);

        assert!(
            (params.max_positive_gain_db() - 6.0).abs() < 1e-5,
            "disabled band should be ignored in max_positive_gain_db"
        );

        let eq = GraphicEqualizer::with_params(sr, params);
        assert_eq!(eq.band_frequency_response_db(5, 1000.0), 0.0);
        assert!(
            (eq.band_frequency_response_db(7, 4000.0) - 6.0).abs() < 0.1,
            "enabled band 7 should keep its +6 dB peak"
        );
        assert!(
            eq.frequency_response_db(1000.0).abs() < 0.5,
            "disabled 1 kHz band should not boost 1 kHz"
        );

        let band_curve = eq.sample_band_curve(7, 64, 20.0, 20_000.0);
        assert_eq!(band_curve.len(), 64);
        assert!(
            band_curve
                .iter()
                .all(|(f, db)| f.is_finite() && db.is_finite())
        );
    }

    #[test]
    fn legacy_eq_parameters_json_deserializes_with_defaults() {
        let legacy_json = r#"{
            "preamp_db": -2.0,
            "gains_db": [3.0, 2.0, 1.0, 0.0, -1.0, 0.0, 1.0, 2.0, 2.5, 3.0],
            "q_factors": [1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414],
            "enabled": true,
            "limiter_enabled": true
        }"#;

        let parsed: EqParameters =
            serde_json::from_str(legacy_json).expect("legacy EqParameters JSON must deserialize");
        assert_eq!(parsed.preamp_db, -2.0);
        assert_eq!(parsed.freqs_hz, BAND_FREQUENCIES);
        assert_eq!(parsed.filter_kinds, DEFAULT_BAND_FILTER_KINDS);
        assert_eq!(parsed.band_enabled, DEFAULT_BAND_ENABLED);
        assert!(!parsed.hpf_enabled);
        assert_eq!(parsed.hpf_freq_hz, DEFAULT_HPF_FREQ_HZ);
        assert!(!parsed.lpf_enabled);
        assert_eq!(parsed.lpf_freq_hz, DEFAULT_LPF_FREQ_HZ);
    }

    #[test]
    fn bypass_passes_audio_unchanged_and_zeroes_curve() {
        let sr = 48_000.0;
        let mut params = EqParameters::flat();
        params.set_preamp(9.0);
        params.set_band_gain(5, 12.0);
        params.enabled = false;

        let mut eq = GraphicEqualizer::with_params(sr, params);
        assert_eq!(eq.frequency_response_db(1000.0), 0.0);

        let (l, r) = eq.process_stereo_sample(0.35, -0.42);
        assert!((l - 0.35).abs() < 1e-6);
        assert!((r + 0.42).abs() < 1e-6);
    }

    #[test]
    fn nan_and_inf_resilience() {
        let mut params = EqParameters {
            preamp_db: f32::NAN,
            gains_db: [f32::INFINITY; BAND_COUNT],
            q_factors: [f32::NEG_INFINITY; BAND_COUNT],
            freqs_hz: [f32::NAN; BAND_COUNT],
            hpf_freq_hz: f32::INFINITY,
            lpf_freq_hz: f32::NEG_INFINITY,
            ..EqParameters::flat()
        };
        let clean = params.sanitized();
        assert_eq!(clean.preamp_db, 0.0);
        assert_eq!(clean.gains_db, [0.0; BAND_COUNT]);
        assert_eq!(clean.q_factors, DEFAULT_BAND_Q_FACTORS);
        assert_eq!(clean.freqs_hz, BAND_FREQUENCIES);
        assert_eq!(clean.hpf_freq_hz, DEFAULT_HPF_FREQ_HZ);
        assert_eq!(clean.lpf_freq_hz, DEFAULT_LPF_FREQ_HZ);

        params.gains_db[2] = 999.0;
        params.gains_db[3] = -999.0;
        let clamped = params.sanitized();
        assert_eq!(clamped.gains_db[2], MAX_GAIN_DB);
        assert_eq!(clamped.gains_db[3], MIN_GAIN_DB);

        let mut eq = GraphicEqualizer::with_params(48_000.0, clamped);
        let (l, r) = eq.process_stereo_sample(f32::NAN, f32::INFINITY);
        assert!(l.is_finite());
        assert!(r.is_finite());
        let (l2, r2) = eq.process_stereo_sample(0.25, -0.25);
        assert!(l2.is_finite());
        assert!(r2.is_finite());
    }

    #[test]
    fn soft_limiter_prevents_clipping_under_extreme_boost() {
        let sr = 48_000.0;
        let mut params = EqParameters::flat();
        params.set_preamp(15.0);
        params.set_band_gain(5, 15.0);
        params.limiter_enabled = true;

        let mut eq = GraphicEqualizer::with_params(sr, params);
        let mut max_abs = 0.0_f32;
        for n in 0..4096 {
            let x = 0.8 * (TAU * 1000.0 * n as f32 / sr).sin();
            let (l, r) = eq.process_stereo_sample(x, x);
            assert!(l.is_finite() && r.is_finite());
            max_abs = max_abs.max(l.abs()).max(r.abs());
        }
        assert!(
            max_abs <= 1.0,
            "limiter failed to cap output within [-1.0, 1.0], peak={max_abs}"
        );
        assert!(eq.meter_snapshot().clipped);
    }

    #[test]
    fn fft_spectrum_detects_1khz_sine_peak() {
        let sr = 48_000.0;
        let mut analyzer = SpectrumAnalyzer::new();
        analyzer.set_smoothing(0.0);

        let mut mono = vec![0.0_f32; DEFAULT_FFT_SIZE * 2];
        for (i, sample) in mono.iter_mut().enumerate() {
            *sample = 0.8 * (TAU * 1000.0 * i as f32 / sr).sin();
        }
        analyzer.push_samples(&mono);
        let bands = analyzer.compute_bands(sr).to_vec();
        let freqs = analyzer.band_frequencies();

        let (peak_idx, &peak_db) = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .expect("spectrum bands should not be empty");
        let peak_freq = freqs[peak_idx];

        assert!(
            (peak_freq - 1000.0).abs() < 120.0,
            "expected spectral peak near 1000 Hz, got {peak_freq} Hz (level {peak_db} dB)"
        );
        assert!(
            peak_db > -10.0,
            "expected strong spectral peak for 0.8 amp sine, got {peak_db} dB"
        );
    }

    #[test]
    fn frequency_curve_and_headroom_helpers_work() {
        let mut params = EqParameters::flat();
        params.set_band_gain(0, 6.5);
        params.set_band_gain(7, 4.0);
        assert!((params.max_positive_gain_db() - 6.5).abs() < 1e-5);
        assert!((params.recommended_headroom_preamp_db() + 6.5).abs() < 1e-5);

        let eq = GraphicEqualizer::with_params(48_000.0, params);
        let curve = eq.sample_frequency_curve(128, 20.0, 20_000.0);
        assert_eq!(curve.len(), 128);
        assert!((curve[0].0 - 20.0).abs() < 0.01);
        assert!((curve[127].0 - 20_000.0).abs() < 1.0);
    }

    #[test]
    fn test_signal_generator_produces_bounded_samples() {
        for kind in [
            TestSignalKind::PinkNoise,
            TestSignalKind::MultiTone,
            TestSignalKind::SineSweep,
        ] {
            let mut generator = TestSignalGenerator::new(48_000.0, kind);
            let mut buf = vec![0.0_f32; 512];
            generator.fill_interleaved_stereo(&mut buf);
            let energy: f32 = buf.iter().map(|s| s * s).sum();
            assert!(energy > 0.0, "expected non-zero energy for {kind:?}");
            assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        }
    }
}
