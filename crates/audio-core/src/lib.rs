pub mod backend;
pub mod backup;
pub mod device;
pub mod error;
pub mod safety;

pub use backend::{AudioBackend, BackendStatus};
pub use backup::{BackedUpFile, ConfigBackup};
pub use device::AudioDevice;
pub use error::AudioError;
pub use safety::{AURA_SINK_NODE_NAME, SafetyGuard};

#[cfg(test)]
mod tests {
    use aura_dsp::{EqParameters, MAX_GAIN_DB, MIN_GAIN_DB, MIN_PREAMP_DB};

    use super::*;

    #[test]
    fn safety_guard_rejects_feedback_loop_targets() {
        for forbidden in [
            AURA_SINK_NODE_NAME,
            "effect_input.auraeq",
            "effect_output.auraeq",
            "alsa_output.aura_eq.stereo",
            "AuraEQ Virtual Sink",
            "my-aura-eq-node",
        ] {
            let err = SafetyGuard::validate_target_device(forbidden)
                .expect_err("expected feedback loop rejection");
            assert!(
                matches!(err, AudioError::FeedbackLoopDetected(_)),
                "expected FeedbackLoopDetected for {forbidden}, got {err:?}"
            );
            assert!(SafetyGuard::is_aura_virtual_node(forbidden));
        }
    }

    #[test]
    fn safety_guard_accepts_physical_devices_and_rejects_empty() {
        SafetyGuard::validate_target_device("alsa_output.pci-0000_00_1f.3.analog-stereo")
            .expect("valid physical PipeWire sink should pass");
        SafetyGuard::validate_target_device("Speakers (Realtek High Definition Audio)")
            .expect("valid Windows output device should pass");

        let empty_err =
            SafetyGuard::validate_target_device("   ").expect_err("empty device id should fail");
        assert!(matches!(empty_err, AudioError::DeviceNotFound(_)));
    }

    #[test]
    fn safety_guard_validates_and_sanitizes_parameters() {
        let mut out_of_range = EqParameters::flat();
        out_of_range.preamp_db = -40.0;
        out_of_range.gains_db[0] = 25.0;
        out_of_range.gains_db[9] = -30.0;

        let sanitized =
            SafetyGuard::validate_params(&out_of_range).expect("finite out-of-range should clamp");
        assert_eq!(sanitized.preamp_db, MIN_PREAMP_DB);
        assert_eq!(sanitized.gains_db[0], MAX_GAIN_DB);
        assert_eq!(sanitized.gains_db[9], MIN_GAIN_DB);

        let mut non_finite = EqParameters::flat();
        non_finite.gains_db[4] = f32::NAN;
        let err = SafetyGuard::validate_params(&non_finite).expect_err("NaN should be rejected");
        assert!(matches!(err, AudioError::ConfigError(_)));

        let mut inf_preamp = EqParameters::flat();
        inf_preamp.preamp_db = f32::INFINITY;
        let err = SafetyGuard::validate_params(&inf_preamp).expect_err("Inf should be rejected");
        assert!(matches!(err, AudioError::ConfigError(_)));

        let mut nan_freq = EqParameters::flat();
        nan_freq.freqs_hz[2] = f32::NAN;
        let err = SafetyGuard::validate_params(&nan_freq).expect_err("NaN freq_hz should fail");
        assert!(matches!(err, AudioError::ConfigError(_)));

        let mut inf_hpf = EqParameters::flat();
        inf_hpf.hpf_freq_hz = f32::INFINITY;
        let err = SafetyGuard::validate_params(&inf_hpf).expect_err("Inf hpf_freq_hz should fail");
        assert!(matches!(err, AudioError::ConfigError(_)));

        let mut neg_inf_lpf = EqParameters::flat();
        neg_inf_lpf.lpf_freq_hz = f32::NEG_INFINITY;
        let err =
            SafetyGuard::validate_params(&neg_inf_lpf).expect_err("Inf lpf_freq_hz should fail");
        assert!(matches!(err, AudioError::ConfigError(_)));

        let mut nan_balance = EqParameters::flat();
        nan_balance.balance = f32::NAN;
        let err = SafetyGuard::validate_params(&nan_balance).expect_err("NaN balance should fail");
        assert!(matches!(err, AudioError::ConfigError(_)));

        let mut nan_bass = EqParameters::flat();
        nan_bass.tone_bass_db = f32::NAN;
        assert!(matches!(
            SafetyGuard::validate_params(&nan_bass),
            Err(AudioError::ConfigError(_))
        ));

        let mut inf_treble = EqParameters::flat();
        inf_treble.tone_treble_db = f32::INFINITY;
        assert!(matches!(
            SafetyGuard::validate_params(&inf_treble),
            Err(AudioError::ConfigError(_))
        ));

        let mut neg_inf_tilt = EqParameters::flat();
        neg_inf_tilt.tone_tilt_db = f32::NEG_INFINITY;
        assert!(matches!(
            SafetyGuard::validate_params(&neg_inf_tilt),
            Err(AudioError::ConfigError(_))
        ));
    }

    #[test]
    fn config_backup_builder_sets_original_default_sink() {
        let default_backup = ConfigBackup::new("PipeWire Filter-Chain", Vec::new(), "test");
        assert!(default_backup.original_default_sink.is_none());
        assert!(default_backup.original_sink_volume_percent.is_none());

        let with_sink = default_backup
            .with_original_default_sink(Some("alsa_output.pci-0000_00_1f.3.analog-stereo".into()))
            .with_original_sink_volume_percent(Some(46));
        assert_eq!(
            with_sink.original_default_sink.as_deref(),
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo")
        );
        assert_eq!(with_sink.original_sink_volume_percent, Some(46));
    }
}
