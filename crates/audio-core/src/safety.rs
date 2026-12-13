use aura_dsp::EqParameters;

use crate::error::AudioError;

pub const AURA_SINK_NODE_NAME: &str = "auraeq_sink";

const FORBIDDEN_PATTERNS: [&str; 5] = [
    "auraeq",
    "aura_eq",
    "aura-eq",
    "effect_input.auraeq",
    "effect_output.auraeq",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct SafetyGuard;

impl SafetyGuard {
    /// Returns `true` if the node/device identifier belongs to AuraEQ's own virtual sink.
    #[must_use]
    pub fn is_aura_virtual_node(identifier: &str) -> bool {
        let lower = identifier.to_ascii_lowercase();
        FORBIDDEN_PATTERNS.iter().any(|pat| lower.contains(pat))
    }

    /// Rejects targeting any AuraEQ virtual sink node to prevent feedback loops.
    pub fn validate_target_device(device_id: &str) -> Result<(), AudioError> {
        let trimmed = device_id.trim();
        if trimmed.is_empty() {
            return Err(AudioError::DeviceNotFound(
                "target device id must not be empty".to_string(),
            ));
        }

        if Self::is_aura_virtual_node(trimmed) {
            return Err(AudioError::FeedbackLoopDetected(trimmed.to_string()));
        }

        Ok(())
    }

    /// Validates that all EQ parameters are finite and returns a bounds-clamped copy.
    pub fn validate_params(params: &EqParameters) -> Result<EqParameters, AudioError> {
        if !params.preamp_db.is_finite() {
            return Err(AudioError::ConfigError(
                "preamp_db must be a finite number".to_string(),
            ));
        }
        for (idx, &gain) in params.gains_db.iter().enumerate() {
            if !gain.is_finite() {
                return Err(AudioError::ConfigError(format!(
                    "band {idx} gain_db must be a finite number"
                )));
            }
        }
        for (idx, &q) in params.q_factors.iter().enumerate() {
            if !q.is_finite() {
                return Err(AudioError::ConfigError(format!(
                    "band {idx} q_factor must be a finite number"
                )));
            }
        }
        for (idx, &freq) in params.freqs_hz.iter().enumerate() {
            if !freq.is_finite() {
                return Err(AudioError::ConfigError(format!(
                    "band {idx} freq_hz must be a finite number"
                )));
            }
        }
        if !params.hpf_freq_hz.is_finite() {
            return Err(AudioError::ConfigError(
                "hpf_freq_hz must be a finite number".to_string(),
            ));
        }
        if !params.lpf_freq_hz.is_finite() {
            return Err(AudioError::ConfigError(
                "lpf_freq_hz must be a finite number".to_string(),
            ));
        }
        if !params.balance.is_finite() {
            return Err(AudioError::ConfigError(
                "balance must be a finite number".to_string(),
            ));
        }
        if !params.tone_bass_db.is_finite() {
            return Err(AudioError::ConfigError(
                "tone_bass_db must be a finite number".to_string(),
            ));
        }
        if !params.tone_treble_db.is_finite() {
            return Err(AudioError::ConfigError(
                "tone_treble_db must be a finite number".to_string(),
            ));
        }
        if !params.tone_tilt_db.is_finite() {
            return Err(AudioError::ConfigError(
                "tone_tilt_db must be a finite number".to_string(),
            ));
        }

        Ok(params.sanitized())
    }
}
