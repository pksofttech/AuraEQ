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
    HPF_MAX_HZ, HPF_MIN_HZ, LPF_MAX_HZ, LPF_MIN_HZ, MAX_BALANCE, MAX_FREQ_HZ, MAX_GAIN_DB,
    MAX_PREAMP_DB, MAX_Q, MAX_TILT_DB, MAX_TONE_DB, MIN_BALANCE, MIN_FREQ_HZ, MIN_GAIN_DB,
    MIN_PREAMP_DB, MIN_Q, MIN_TILT_DB, MIN_TONE_DB, SHELF_DEFAULT_Q, TONE_BASS_FREQ_HZ,
    TONE_TILT_FREQ_HZ, TONE_TILT_Q, TONE_TREBLE_FREQ_HZ, db_to_linear, format_freq_label,
    format_musical_note, linear_to_db,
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
        for kind in TestSignalKind::ALL {
            let mut generator = TestSignalGenerator::new(48_000.0, kind);
            let mut buf = vec![0.0_f32; 512];
            generator.fill_interleaved_stereo(&mut buf);
            let energy: f32 = buf.iter().map(|s| s * s).sum();
            assert!(energy > 0.0, "expected non-zero energy for {kind:?}");
            assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        }

        // Verify serde roundtrip on TestSignalKind
        for kind in TestSignalKind::ALL {
            let json = serde_json::to_string(&kind).expect("serialize TestSignalKind");
            let parsed: TestSignalKind =
                serde_json::from_str(&json).expect("deserialize TestSignalKind");
            assert_eq!(parsed, kind);
        }
    }

    #[test]
    fn stereo_balance_uses_safe_attenuation_only_pan_law() {
        let mut params = EqParameters::flat();
        assert_eq!(params.balance_gains(), (1.0, 1.0));

        params.set_balance(-0.5);
        let (l, r) = params.balance_gains();
        assert!((l - 1.0).abs() < 1e-6);
        assert!((r - 0.5).abs() < 1e-6);

        params.set_balance(1.0);
        let (l, r) = params.balance_gains();
        assert!(l.abs() < 1e-6);
        assert!((r - 1.0).abs() < 1e-6);

        params.set_balance(f32::NAN);
        assert_eq!(params.balance, 0.0);
        assert_eq!(params.balance_gains(), (1.0, 1.0));

        params.balance = -2.5;
        let clean = params.sanitized();
        assert_eq!(clean.balance, MIN_BALANCE);
        assert_eq!(clean.balance_gains(), (1.0, 0.0));

        // Verify DSP stereo processing applies attenuation to right channel when panned left
        let mut left_pan = EqParameters::flat();
        left_pan.set_balance(-0.5);
        let mut eq = GraphicEqualizer::with_params(48_000.0, left_pan);
        let (out_l, out_r) = eq.process_stereo_sample(0.4, 0.4);
        assert!((out_l - 0.4).abs() < 1e-5);
        assert!((out_r - 0.2).abs() < 1e-5);

        // Reset flat resets balance to 0.0
        let mut reset_params = EqParameters::flat();
        reset_params.set_balance(0.75);
        reset_params.reset_flat();
        assert_eq!(reset_params.balance, 0.0);
    }

    #[test]
    fn rms_meter_matches_sine_wave_crest_factor_and_resets() {
        let sr = 48_000.0;
        let mut eq = GraphicEqualizer::new(sr);
        let amp = 0.5_f32;
        // Integer number of cycles of 1000 Hz at 48 kHz (48 samples/cycle * 100 cycles = 4800)
        for n in 0..4800 {
            let s = amp * (TAU * 1000.0 * n as f32 / sr).sin();
            let _ = eq.process_stereo_sample(s, s * 0.5);
        }

        let snap = eq.meter_snapshot();
        // Sine wave RMS is Peak - 3.0103 dB
        let diff_l = snap.peak_left_db - snap.rms_left_db;
        let diff_r = snap.peak_right_db - snap.rms_right_db;
        assert!(
            (diff_l - 3.0103).abs() < 0.05,
            "expected left Peak-RMS ~3.01 dB, got {diff_l}"
        );
        assert!(
            (diff_r - 3.0103).abs() < 0.05,
            "expected right Peak-RMS ~3.01 dB, got {diff_r}"
        );
        // Right channel is half amplitude (-6.02 dB relative to left)
        assert!(
            ((snap.rms_left_db - snap.rms_right_db) - 6.0206).abs() < 0.05,
            "expected 6.02 dB L/R RMS delta"
        );

        eq.reset_meters();
        let cleared = eq.meter_snapshot();
        assert_eq!(cleared.rms_left_db, -120.0);
        assert_eq!(cleared.rms_right_db, -120.0);
        assert_eq!(cleared.peak_left_db, -120.0);
        assert_eq!(cleared.peak_right_db, -120.0);
    }

    #[test]
    fn spectrum_peak_hold_tracks_decays_and_resets() {
        let sr = 48_000.0;
        let mut analyzer = SpectrumAnalyzer::new();
        analyzer.set_smoothing(0.0);
        analyzer.set_peak_decay(1.5);

        let mut tone = vec![0.0_f32; DEFAULT_FFT_SIZE];
        for (i, sample) in tone.iter_mut().enumerate() {
            *sample = 0.8 * (TAU * 1000.0 * i as f32 / sr).sin();
        }
        analyzer.push_samples(&tone);
        let bands = analyzer.compute_bands(sr).to_vec();
        let peaks_initial = analyzer.peak_hold_db().to_vec();
        assert_eq!(peaks_initial.len(), bands.len());
        let (peak_idx, &peak_val) = peaks_initial
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .expect("peaks non-empty");
        assert!((peak_val - bands[peak_idx]).abs() < 1e-4);
        assert!(peak_val > -10.0);

        // Push silence -> live band drops to floor, peak-hold decays by 1.5 dB
        let silence = vec![0.0_f32; DEFAULT_FFT_SIZE];
        analyzer.push_samples(&silence);
        let _ = analyzer.compute_bands(sr);
        let decayed = analyzer.peak_hold_db()[peak_idx];
        assert!(
            ((peak_val - decayed) - 1.5).abs() < 1e-3,
            "expected peak hold to decay by 1.5 dB, before={peak_val}, after={decayed}"
        );

        analyzer.reset_peak_hold();
        assert!(
            analyzer
                .peak_hold_db()
                .iter()
                .all(|&v| (v - MIN_SPECTRUM_DB).abs() < 1e-5)
        );
    }

    #[test]
    fn format_musical_note_maps_standard_pitches_and_rejects_invalid() {
        assert_eq!(format_musical_note(440.0), "A4");
        assert_eq!(format_musical_note(261.63), "C4");
        assert_eq!(format_musical_note(880.0), "A5");
        assert_eq!(format_musical_note(220.0), "A3");
        assert_eq!(format_musical_note(f32::NAN), "");
        assert_eq!(format_musical_note(f32::INFINITY), "");
        assert_eq!(format_musical_note(10.0), "");
        assert_eq!(format_musical_note(25_000.0), "");
    }

    #[test]
    fn master_tone_tilt_pivots_at_1khz_and_shapes_lows_and_highs() {
        let sr = 48_000.0;
        let mut params = EqParameters::flat();
        assert!(!params.has_active_tone());
        params.set_tone_tilt(4.0);
        assert!(params.has_active_tone());

        let mut eq = GraphicEqualizer::with_params(sr, params);
        let at_1k = eq.tone_frequency_response_db(1000.0);
        let at_30 = eq.tone_frequency_response_db(30.0);
        let at_16k = eq.tone_frequency_response_db(16_000.0);

        assert!(
            at_1k.abs() < 0.05,
            "Tilt +4 dB must pivot within 0.05 dB of 0 dB at 1 kHz, got {at_1k}"
        );
        assert!(
            (at_30 - (-4.0)).abs() < 0.35,
            "Tilt +4 dB should cut 30 Hz near -4 dB, got {at_30}"
        );
        assert!(
            (at_16k - 4.0).abs() < 0.35,
            "Tilt +4 dB should boost 16 kHz near +4 dB, got {at_16k}"
        );
        assert!(
            (eq.frequency_response_db(1000.0) - at_1k).abs() < 1e-4,
            "composite response should match tone response on flat bands"
        );

        let measured_1k = measure_sine_gain_db(&mut eq, 1000.0, sr);
        assert!(
            (measured_1k - at_1k).abs() < 0.15,
            "measured 1 kHz tilt gain ({measured_1k}) should match analytic ({at_1k})"
        );
        eq.reset_filter_states();
        let measured_100 = measure_sine_gain_db(&mut eq, 100.0, sr);
        let analytic_100 = eq.frequency_response_db(100.0);
        assert!(
            (measured_100 - analytic_100).abs() < 0.2,
            "measured 100 Hz tilt gain ({measured_100}) should match analytic ({analytic_100})"
        );

        let tone_curve = eq.sample_tone_curve(64, 20.0, 20_000.0);
        assert_eq!(tone_curve.len(), 64);
        assert!(
            tone_curve
                .iter()
                .all(|(f, db)| f.is_finite() && db.is_finite())
        );
    }

    #[test]
    fn master_tone_bass_and_treble_shelves_match_analytic_and_sine_response() {
        let sr = 48_000.0;

        // Bass +6 dB
        let mut bass_params = EqParameters::flat();
        bass_params.set_tone_bass(6.0);
        assert!(bass_params.has_active_tone());
        assert!((bass_params.max_positive_gain_db() - 6.0).abs() < 1e-5);
        let mut bass_eq = GraphicEqualizer::with_params(sr, bass_params);

        let bass_45 = bass_eq.frequency_response_db(45.0);
        let bass_2k = bass_eq.frequency_response_db(2000.0);
        assert!(
            (5.0..=6.2).contains(&bass_45),
            "Bass +6 dB should boost 45 Hz cleanly, got {bass_45}"
        );
        assert!(
            bass_2k.abs() < 0.15,
            "Bass +6 dB should leave 2 kHz near 0 dB, got {bass_2k}"
        );
        let measured_45 = measure_sine_gain_db(&mut bass_eq, 45.0, sr);
        assert!(
            (measured_45 - bass_45).abs() < 0.25,
            "measured 45 Hz sine ({measured_45}) should match analytic ({bass_45})"
        );

        // Treble +6 dB
        let mut treble_params = EqParameters::flat();
        treble_params.set_tone_treble(6.0);
        assert!(treble_params.has_active_tone());
        let mut treble_eq = GraphicEqualizer::with_params(sr, treble_params);

        let treble_14k = treble_eq.frequency_response_db(14_000.0);
        let treble_200 = treble_eq.frequency_response_db(200.0);
        assert!(
            (4.8..=6.2).contains(&treble_14k),
            "Treble +6 dB should boost 14 kHz cleanly, got {treble_14k}"
        );
        assert!(
            treble_200.abs() < 0.15,
            "Treble +6 dB should leave 200 Hz near 0 dB, got {treble_200}"
        );
        let measured_14k = measure_sine_gain_db(&mut treble_eq, 14_000.0, sr);
        assert!(
            (measured_14k - treble_14k).abs() < 0.25,
            "measured 14 kHz sine ({measured_14k}) should match analytic ({treble_14k})"
        );

        // Reset tone & sanitization / headroom checks
        let mut combined = EqParameters::flat();
        combined.set_band_gain(2, 3.0);
        combined.set_tone_bass(5.0);
        combined.set_tone_tilt(-2.0);
        assert!((combined.max_positive_gain_db() - 10.0).abs() < 1e-5);
        combined.reset_tone();
        assert!(!combined.has_active_tone());
        assert!((combined.max_positive_gain_db() - 3.0).abs() < 1e-5);

        let mut bad = EqParameters::flat();
        bad.tone_bass_db = f32::NAN;
        bad.tone_treble_db = 99.0;
        bad.tone_tilt_db = -99.0;
        let clean = bad.sanitized();
        assert_eq!(clean.tone_bass_db, 0.0);
        assert_eq!(clean.tone_treble_db, MAX_TONE_DB);
        assert_eq!(clean.tone_tilt_db, MIN_TILT_DB);
    }
}
