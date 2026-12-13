//! PipeWire filter-chain configuration generator for AuraEQ.

use std::fmt::Write as _;

use aura_audio_core::{AURA_SINK_NODE_NAME, AudioError, SafetyGuard};
use aura_dsp::{
    BAND_COUNT, EqParameters, FilterKind, MAX_PREAMP_DB, MIN_PREAMP_DB, SHELF_DEFAULT_Q,
    TONE_BASS_FREQ_HZ, TONE_TILT_FREQ_HZ, TONE_TILT_Q, TONE_TREBLE_FREQ_HZ,
};

/// Filename installed into `~/.config/pipewire/pipewire.conf.d/`.
pub const AURAEQ_CONF_FILENAME: &str = "99-auraeq-filter-chain.conf";

/// Output playback node name used by AuraEQ's PipeWire filter-chain.
pub const AURA_OUTPUT_NODE_NAME: &str = "auraeq_output";

/// Safe lower clamp for dB-to-linear conversion (-60 dB = 0.001 linear).
const MIN_LINEAR_CONVERSION_DB: f32 = -60.0;

/// Safe maximum combined positive boost (preamp + peak band gain) when limiter guard is enabled.
const MAX_SAFE_EFFECTIVE_BOOST_DB: f32 = MAX_PREAMP_DB;

/// Converts decibels to a linear amplitude multiplier, safely clamped to prevent runaway gain.
#[must_use]
pub fn db_to_linear(db: f32) -> f64 {
    if !db.is_finite() {
        return 1.0;
    }
    let clamped = db.clamp(MIN_LINEAR_CONVERSION_DB, MAX_PREAMP_DB);
    10_f64.powf(f64::from(clamped) / 20.0)
}

/// Computes the effective linear preamp gain for PipeWire's `mixer` node.
#[must_use]
pub(crate) fn effective_preamp_linear(params: &EqParameters) -> f64 {
    if !params.enabled {
        return 1.0;
    }

    let mut effective_db = params.preamp_db.clamp(MIN_PREAMP_DB, MAX_PREAMP_DB);
    if params.limiter_enabled && effective_db > 0.0 {
        let peak_band_db = params.max_positive_gain_db();
        let allowed_positive = (MAX_SAFE_EFFECTIVE_BOOST_DB - peak_band_db).max(0.0);
        effective_db = effective_db.min(allowed_positive);
    }

    db_to_linear(effective_db)
}

/// Escapes a string for inclusion inside a PipeWire SPA-JSON double-quoted literal.
fn escape_pw_string(input: &str) -> Result<String, AudioError> {
    if input.chars().any(|c| c.is_control()) {
        return Err(AudioError::ConfigError(
            "target device identifier contains invalid control characters".to_string(),
        ));
    }

    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    Ok(out)
}

/// Returns the PipeWire builtin biquad filter label for a given [`FilterKind`].
#[must_use]
pub(crate) const fn filter_kind_label(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::LowShelf => "bq_lowshelf",
        FilterKind::Peaking => "bq_peaking",
        FilterKind::HighShelf => "bq_highshelf",
        FilterKind::HighPass => "bq_highpass",
        FilterKind::LowPass => "bq_lowpass",
        FilterKind::Notch => "bq_notch",
    }
}

/// Structural graph topology of AuraEQ's PipeWire filter-chain.
///
/// Any change to this struct requires reloading the PipeWire filter-chain graph rather
/// than issuing a fast `pw-cli set-param` property update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PipeWireTopology {
    pub hpf_active: bool,
    pub lpf_active: bool,
    pub tone_active: bool,
    pub band_labels: [&'static str; BAND_COUNT],
}

/// Computes the PipeWire filter-chain node topology for `params`.
#[must_use]
pub(crate) fn topology_for_params(params: &EqParameters) -> PipeWireTopology {
    let mut band_labels = ["bq_peaking"; BAND_COUNT];
    for (idx, slot) in band_labels.iter_mut().enumerate() {
        let kind = params.filter_kinds[idx];
        *slot = if (params.enabled && params.band_enabled[idx]) || kind.uses_gain() {
            filter_kind_label(kind)
        } else {
            "copy"
        };
    }
    PipeWireTopology {
        hpf_active: params.enabled && params.hpf_enabled,
        lpf_active: params.enabled && params.lpf_enabled,
        tone_active: params.enabled && params.has_active_tone(),
        band_labels,
    }
}

#[inline]
fn normalize_zero(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}

/// Appends the `libpipewire-module-filter-chain` module block into `conf`.
fn append_filter_chain_module_block(
    conf: &mut String,
    sanitized: &EqParameters,
    escaped_target: Option<&str>,
) {
    let preamp_linear = effective_preamp_linear(sanitized);
    let topology = topology_for_params(sanitized);
    let mut chain: Vec<String> = Vec::with_capacity(BAND_COUNT + 7);

    conf.push_str("    { name = libpipewire-module-filter-chain\n");
    conf.push_str("        args = {\n");
    conf.push_str("            node.description = \"AuraEQ 10-Band Equalizer\"\n");
    conf.push_str("            media.name       = \"AuraEQ 10-Band Equalizer\"\n");
    conf.push_str("            filter.graph = {\n");
    conf.push_str("                nodes = [\n");

    // Preamp mixer stage
    let _ = writeln!(conf, "                    {{");
    let _ = writeln!(conf, "                        type  = builtin");
    let _ = writeln!(conf, "                        name  = preamp");
    let _ = writeln!(conf, "                        label = mixer");
    let _ = writeln!(
        conf,
        "                        control = {{ \"Gain 1\" = {preamp_linear:.6} }}"
    );
    let _ = writeln!(conf, "                    }}");
    chain.push("preamp".to_string());

    // Optional dedicated high-pass filter stage
    if topology.hpf_active {
        let hpf_freq = sanitized.hpf_freq_hz;
        let _ = writeln!(conf, "                    {{");
        let _ = writeln!(conf, "                        type  = builtin");
        let _ = writeln!(conf, "                        name  = hpf");
        let _ = writeln!(conf, "                        label = bq_highpass");
        let _ = writeln!(
            conf,
            "                        control = {{ \"Freq\" = {hpf_freq:.1} \"Q\" = {SHELF_DEFAULT_Q:.4} }}"
        );
        let _ = writeln!(conf, "                    }}");
        chain.push("hpf".to_string());
    }

    // Optional dedicated low-pass filter stage
    if topology.lpf_active {
        let lpf_freq = sanitized.lpf_freq_hz;
        let _ = writeln!(conf, "                    {{");
        let _ = writeln!(conf, "                        type  = builtin");
        let _ = writeln!(conf, "                        name  = lpf");
        let _ = writeln!(conf, "                        label = bq_lowpass");
        let _ = writeln!(
            conf,
            "                        control = {{ \"Freq\" = {lpf_freq:.1} \"Q\" = {SHELF_DEFAULT_Q:.4} }}"
        );
        let _ = writeln!(conf, "                    }}");
        chain.push("lpf".to_string());
    }

    // 10 EQ biquad bands
    for idx in 0..BAND_COUNT {
        let band_num = idx + 1;
        let node_name = format!("eq_band_{band_num}");
        let label = topology.band_labels[idx];
        let kind = sanitized.filter_kinds[idx];
        let freq = sanitized.freqs_hz[idx];
        let q = sanitized.q_factors[idx];

        let _ = writeln!(conf, "                    {{");
        let _ = writeln!(conf, "                        type  = builtin");
        let _ = writeln!(conf, "                        name  = {node_name}");
        let _ = writeln!(conf, "                        label = {label}");
        if label != "copy" {
            if kind.uses_gain() {
                let gain = if sanitized.enabled && sanitized.band_enabled[idx] {
                    sanitized.gains_db[idx]
                } else {
                    0.0
                };
                let _ = writeln!(
                    conf,
                    "                        control = {{ \"Freq\" = {freq:.1} \"Q\" = {q:.4} \"Gain\" = {gain:.2} }}"
                );
            } else {
                let _ = writeln!(
                    conf,
                    "                        control = {{ \"Freq\" = {freq:.1} \"Q\" = {q:.4} }}"
                );
            }
        }
        let _ = writeln!(conf, "                    }}");
        chain.push(node_name);
    }

    // Optional Master Tone layer (Bass / Treble / Tilt shelves)
    if topology.tone_active {
        let tone_nodes: [(&str, &str, f32, f32, f32); 4] = [
            (
                "tone_bass",
                "bq_lowshelf",
                TONE_BASS_FREQ_HZ,
                SHELF_DEFAULT_Q,
                normalize_zero(sanitized.tone_bass_db),
            ),
            (
                "tone_treble",
                "bq_highshelf",
                TONE_TREBLE_FREQ_HZ,
                SHELF_DEFAULT_Q,
                normalize_zero(sanitized.tone_treble_db),
            ),
            (
                "tone_tilt_low",
                "bq_lowshelf",
                TONE_TILT_FREQ_HZ,
                TONE_TILT_Q,
                normalize_zero(-sanitized.tone_tilt_db),
            ),
            (
                "tone_tilt_high",
                "bq_highshelf",
                TONE_TILT_FREQ_HZ,
                TONE_TILT_Q,
                normalize_zero(sanitized.tone_tilt_db),
            ),
        ];

        for (node_name, label, freq, q, gain) in tone_nodes {
            let _ = writeln!(conf, "                    {{");
            let _ = writeln!(conf, "                        type  = builtin");
            let _ = writeln!(conf, "                        name  = {node_name}");
            let _ = writeln!(conf, "                        label = {label}");
            let _ = writeln!(
                conf,
                "                        control = {{ \"Freq\" = {freq:.1} \"Q\" = {q:.4} \"Gain\" = {gain:.2} }}"
            );
            let _ = writeln!(conf, "                    }}");
            chain.push(node_name.to_string());
        }
    }

    conf.push_str("                ]\n");
    conf.push_str("                links = [\n");
    for pair in chain.windows(2) {
        let prev = &pair[0];
        let next = &pair[1];
        let _ = writeln!(
            conf,
            "                    {{ output = \"{prev}:Out\" input = \"{next}:In\" }}"
        );
    }
    conf.push_str("                ]\n");
    conf.push_str("                inputs  = [ \"preamp:In 1\" ]\n");
    if topology.tone_active {
        conf.push_str("                outputs = [ \"tone_tilt_high:Out\" ]\n");
    } else {
        conf.push_str("                outputs = [ \"eq_band_10:Out\" ]\n");
    }
    conf.push_str("            }\n");
    conf.push_str("            audio.channels = 2\n");
    conf.push_str("            audio.position = [ FL FR ]\n");
    conf.push_str("            capture.props = {\n");
    let _ = writeln!(
        conf,
        "                node.name   = \"{AURA_SINK_NODE_NAME}\""
    );
    conf.push_str("                media.class = \"Audio/Sink\"\n");
    conf.push_str("            }\n");
    conf.push_str("            playback.props = {\n");
    let _ = writeln!(
        conf,
        "                node.name     = \"{AURA_OUTPUT_NODE_NAME}\""
    );
    conf.push_str("                node.passive  = true\n");
    if let Some(target) = escaped_target {
        let _ = writeln!(conf, "                target.object = \"{target}\"");
    }
    conf.push_str("            }\n");
    conf.push_str("        }\n");
    conf.push_str("    }\n");
}

/// Validates parameters and optional target device, returning sanitized params and escaped target.
fn validate_and_escape(
    params: &EqParameters,
    target_device_id: Option<&str>,
) -> Result<(EqParameters, Option<String>), AudioError> {
    let sanitized = SafetyGuard::validate_params(params)?;

    let escaped_target = match target_device_id {
        Some(raw_id) => {
            SafetyGuard::validate_target_device(raw_id)?;
            Some(escape_pw_string(raw_id.trim())?)
        }
        None => None,
    };

    Ok((sanitized, escaped_target))
}

/// Generates a drop-in PipeWire 1.0.5 `libpipewire-module-filter-chain` configuration file
/// implementing a 10-band stereo parametric equalizer with a preamp mixer stage.
pub fn generate_pipewire_filter_chain_conf(
    params: &EqParameters,
    target_device_id: Option<&str>,
) -> Result<String, AudioError> {
    let (sanitized, escaped_target) = validate_and_escape(params, target_device_id)?;

    let mut conf = String::with_capacity(3072);
    conf.push_str("# Generated by AuraEQ - 10-Band Parametric Equalizer for PipeWire\n");
    conf.push_str("# Install path: ~/.config/pipewire/pipewire.conf.d/");
    conf.push_str(AURAEQ_CONF_FILENAME);
    conf.push_str("\n\n");

    conf.push_str("context.modules = [\n");
    append_filter_chain_module_block(&mut conf, &sanitized, escaped_target.as_deref());
    conf.push_str("]\n");

    Ok(conf)
}

/// Generates a complete standalone PipeWire 1.0.5 filter-chain configuration runnable directly
/// via `pipewire -c <file>` without restarting the user's PipeWire daemon.
pub fn generate_standalone_filter_chain_conf(
    params: &EqParameters,
    target_device_id: Option<&str>,
) -> Result<String, AudioError> {
    let (sanitized, escaped_target) = validate_and_escape(params, target_device_id)?;

    let mut conf = String::with_capacity(3584);
    conf.push_str("# Generated by AuraEQ - Standalone PipeWire 1.0.5 Filter-Chain\n");
    conf.push_str("# Run via: pipewire -c <this-file>\n\n");

    conf.push_str("context.properties = {\n");
    conf.push_str("    log.level = 0\n");
    conf.push_str("}\n\n");

    conf.push_str("context.spa-libs = {\n");
    conf.push_str("    audio.convert.* = audioconvert/libspa-audioconvert\n");
    conf.push_str("    support.*       = support/libspa-support\n");
    conf.push_str("}\n\n");

    conf.push_str("context.modules = [\n");
    conf.push_str("    { name = libpipewire-module-rt\n");
    conf.push_str("        flags = [ ifexists nofail ]\n");
    conf.push_str("    }\n");
    conf.push_str("    { name = libpipewire-module-protocol-native }\n");
    conf.push_str("    { name = libpipewire-module-client-node }\n");
    conf.push_str("    { name = libpipewire-module-adapter }\n");
    append_filter_chain_module_block(&mut conf, &sanitized, escaped_target.as_deref());
    conf.push_str("]\n");

    Ok(conf)
}

#[cfg(test)]
mod tests {
    use aura_audio_core::AudioError;
    use aura_dsp::EqParameters;

    use super::*;

    #[test]
    fn db_to_linear_handles_bounds_and_non_finite() {
        assert!((db_to_linear(0.0) - 1.0).abs() < 1e-12);
        assert!((db_to_linear(-6.0) - 0.501_187_233_627).abs() < 1e-6);
        assert!((db_to_linear(6.0) - 1.995_262_314_969).abs() < 1e-6);
        assert!((db_to_linear(f32::NAN) - 1.0).abs() < 1e-12);
        assert!((db_to_linear(f32::INFINITY) - 1.0).abs() < 1e-12);
        // Clamped at MAX_PREAMP_DB (+15 dB)
        assert!((db_to_linear(50.0) - db_to_linear(MAX_PREAMP_DB)).abs() < 1e-12);
    }

    #[test]
    fn generates_valid_10_band_pipewire_filter_chain() {
        let mut params = EqParameters::flat();
        params.preamp_db = -3.0;
        params.gains_db = [4.0, 2.5, 1.0, 0.0, -1.5, 0.5, 1.5, 2.0, 3.0, 3.5];

        let conf = generate_pipewire_filter_chain_conf(
            &params,
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo"),
        )
        .expect("valid params and physical target should generate config");

        assert!(conf.contains("name = libpipewire-module-filter-chain"));
        assert!(conf.contains("node.description = \"AuraEQ 10-Band Equalizer\""));
        assert!(conf.contains("media.name       = \"AuraEQ 10-Band Equalizer\""));
        assert!(conf.contains("name  = preamp"));
        assert!(conf.contains("label = mixer"));
        assert_eq!(conf.matches("label = bq_lowshelf").count(), 1);
        assert_eq!(conf.matches("label = bq_highshelf").count(), 1);
        assert_eq!(conf.matches("label = bq_peaking").count(), BAND_COUNT - 2);

        for band in 1..=10 {
            assert!(
                conf.contains(&format!("name  = eq_band_{band}")),
                "missing eq_band_{band}"
            );
        }

        assert!(conf.contains("{ output = \"preamp:Out\" input = \"eq_band_1:In\" }"));
        assert!(conf.contains("{ output = \"eq_band_9:Out\" input = \"eq_band_10:In\" }"));
        assert!(conf.contains("inputs  = [ \"preamp:In 1\" ]"));
        assert!(conf.contains("outputs = [ \"eq_band_10:Out\" ]"));
        assert!(conf.contains("audio.channels = 2"));
        assert!(conf.contains("audio.position = [ FL FR ]"));
        assert!(conf.contains("node.name   = \"auraeq_sink\""));
        assert!(conf.contains("media.class = \"Audio/Sink\""));
        assert!(conf.contains("node.name     = \"auraeq_output\""));
        assert!(conf.contains("node.passive  = true"));
        assert!(conf.contains("target.object = \"alsa_output.pci-0000_00_1f.3.analog-stereo\""));
        assert!(conf.contains("\"Gain 1\" = 0.707946"));
        assert!(conf.contains("\"Freq\" = 45.0"));
        assert!(conf.contains("\"Freq\" = 12000.0"));
    }

    #[test]
    fn generates_hpf_lpf_notch_and_copy_bypass_nodes_with_topology_tracking() {
        let mut params = EqParameters::flat();
        params.set_hpf(true, 90.0);
        params.set_lpf(true, 15_000.0);
        params.set_band_filter_kind(3, FilterKind::Notch);
        params.set_band_freq(3, 300.0);
        params.set_band_q(3, 6.0);
        params.set_band_filter_kind(4, FilterKind::HighPass);
        params.set_band_enabled(4, false);
        params.set_band_gain(5, 5.0);
        params.set_band_enabled(5, false);

        let conf = generate_pipewire_filter_chain_conf(&params, None)
            .expect("parametric config with HPF/LPF/Notch should generate");

        assert!(conf.contains("name  = hpf"));
        assert!(conf.contains("label = bq_highpass"));
        assert!(conf.contains(&format!("\"Freq\" = 90.0 \"Q\" = {SHELF_DEFAULT_Q:.4}")));
        assert!(conf.contains("name  = lpf"));
        assert!(conf.contains("label = bq_lowpass"));
        assert!(conf.contains(&format!("\"Freq\" = 15000.0 \"Q\" = {SHELF_DEFAULT_Q:.4}")));
        assert!(conf.contains("{ output = \"preamp:Out\" input = \"hpf:In\" }"));
        assert!(conf.contains("{ output = \"hpf:Out\" input = \"lpf:In\" }"));
        assert!(conf.contains("{ output = \"lpf:Out\" input = \"eq_band_1:In\" }"));

        // Band 4 (idx 3): active Notch -> bq_notch without Gain control
        assert!(conf.contains("name  = eq_band_4\n                        label = bq_notch\n                        control = { \"Freq\" = 300.0 \"Q\" = 6.0000 }"));
        // Band 5 (idx 4): disabled non-gain band -> copy node without control line
        assert!(conf.contains(
            "name  = eq_band_5\n                        label = copy\n                    }"
        ));
        // Band 6 (idx 5): disabled peaking band -> stays bq_peaking with 0.00 gain
        assert!(conf.contains("name  = eq_band_6\n                        label = bq_peaking\n                        control = { \"Freq\" = 1000.0 \"Q\" = 1.4142 \"Gain\" = 0.00 }"));

        // Topology equality / inequality checks
        let topo_base = topology_for_params(&params);
        let mut same_topo = params.clone();
        same_topo.set_band_gain(0, 4.0);
        same_topo.set_hpf(true, 110.0);
        assert_eq!(topo_base, topology_for_params(&same_topo));

        let mut diff_hpf = params.clone();
        diff_hpf.set_hpf(false, 90.0);
        assert_ne!(topo_base, topology_for_params(&diff_hpf));

        let mut diff_kind = params.clone();
        diff_kind.set_band_filter_kind(3, FilterKind::Peaking);
        assert_ne!(topo_base, topology_for_params(&diff_kind));

        let mut diff_non_gain_enable = params.clone();
        diff_non_gain_enable.set_band_enabled(4, true);
        assert_ne!(topo_base, topology_for_params(&diff_non_gain_enable));

        // Master bypass turns off HPF/LPF and switches active Notch band to copy
        let mut bypassed = params;
        bypassed.enabled = false;
        let topo_bypassed = topology_for_params(&bypassed);
        assert!(!topo_bypassed.hpf_active);
        assert!(!topo_bypassed.lpf_active);
        assert_eq!(topo_bypassed.band_labels[3], "copy");
        assert_eq!(topo_bypassed.band_labels[4], "copy");
        assert_ne!(topo_base, topo_bypassed);
    }

    #[test]
    fn bypassed_config_zeros_all_gains_and_sets_unity_preamp() {
        let mut params = EqParameters::flat();
        params.enabled = false;
        params.preamp_db = -6.0;
        params.gains_db = [6.0; BAND_COUNT];

        let conf = generate_pipewire_filter_chain_conf(&params, None)
            .expect("bypassed config should generate");

        assert!(conf.contains("\"Gain 1\" = 1.000000"));
        assert_eq!(conf.matches("\"Gain\" = 0.00").count(), BAND_COUNT);
        assert!(!conf.contains("target.object"));
    }

    #[test]
    fn rejects_feedback_loop_targets() {
        let params = EqParameters::flat();
        for forbidden in ["auraeq_sink", "effect_input.auraeq", "aura_eq_virtual"] {
            let err = generate_pipewire_filter_chain_conf(&params, Some(forbidden))
                .expect_err("must reject AuraEQ virtual sink as target");
            assert!(
                matches!(err, AudioError::FeedbackLoopDetected(_)),
                "expected FeedbackLoopDetected for {forbidden}, got {err:?}"
            );
        }
    }

    #[test]
    fn caps_excessive_positive_preamp_when_limiter_enabled() {
        let mut params = EqParameters::flat();
        params.limiter_enabled = true;
        params.preamp_db = 15.0;
        params.gains_db[0] = 15.0;

        let linear = effective_preamp_linear(&params);
        assert!(
            (linear - 1.0).abs() < 1e-9,
            "positive preamp should be capped to unity when peak band is already +15 dB, got {linear}"
        );
    }

    #[test]
    fn rejects_control_chars_in_target_device() {
        let params = EqParameters::flat();
        let err = generate_pipewire_filter_chain_conf(&params, Some("alsa_output\nmalicious"))
            .expect_err("control characters in target.object must be rejected");
        assert!(matches!(err, AudioError::ConfigError(_)));
    }

    #[test]
    fn generates_standalone_pipewire_filter_chain_with_required_modules_and_guards() {
        let mut params = EqParameters::flat();
        params.preamp_db = -2.0;
        params.gains_db = [3.0, 2.0, 1.0, 0.0, -1.0, 0.5, 1.5, 2.5, 3.0, 4.0];

        let conf = generate_standalone_filter_chain_conf(
            &params,
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo"),
        )
        .expect("standalone filter-chain config should generate");

        assert!(conf.contains("context.properties = {"));
        assert!(conf.contains("log.level = 0"));
        assert!(conf.contains("context.spa-libs = {"));
        assert!(conf.contains("audio.convert.* = audioconvert/libspa-audioconvert"));
        assert!(conf.contains("support.*       = support/libspa-support"));
        assert!(conf.contains("libpipewire-module-rt"));
        assert!(conf.contains("flags = [ ifexists nofail ]"));
        assert!(conf.contains("libpipewire-module-protocol-native"));
        assert!(conf.contains("libpipewire-module-client-node"));
        assert!(conf.contains("libpipewire-module-adapter"));
        assert!(conf.contains("libpipewire-module-filter-chain"));
        assert!(conf.contains("target.object = \"alsa_output.pci-0000_00_1f.3.analog-stereo\""));

        for band in 1..=BAND_COUNT {
            assert!(
                conf.contains(&format!("name  = eq_band_{band}")),
                "standalone config missing eq_band_{band}"
            );
        }

        // Feedback loop guard must also reject AuraEQ virtual sink
        let err = generate_standalone_filter_chain_conf(&params, Some("auraeq_sink"))
            .expect_err("standalone config must reject feedback loop targets");
        assert!(matches!(err, AudioError::FeedbackLoopDetected(_)));
    }

    #[test]
    fn master_tone_appends_pipewire_shelf_nodes_and_tracks_topology() {
        let flat = EqParameters::flat();
        let flat_topo = topology_for_params(&flat);
        assert!(!flat_topo.tone_active);
        let flat_conf = generate_pipewire_filter_chain_conf(&flat, None).expect("flat config");
        assert!(!flat_conf.contains("tone_bass"));
        assert!(flat_conf.contains("outputs = [ \"eq_band_10:Out\" ]"));

        let mut toned = EqParameters::flat();
        toned.set_tone_bass(4.0);
        toned.set_tone_treble(-2.0);
        toned.set_tone_tilt(1.5);

        let toned_topo = topology_for_params(&toned);
        assert!(toned_topo.tone_active);
        assert_ne!(flat_topo, toned_topo);

        let toned_conf = generate_pipewire_filter_chain_conf(&toned, None).expect("toned config");
        assert!(toned_conf.contains("name  = tone_bass\n                        label = bq_lowshelf\n                        control = { \"Freq\" = 105.0 \"Q\" = 0.7071 \"Gain\" = 4.00 }"));
        assert!(toned_conf.contains("name  = tone_treble\n                        label = bq_highshelf\n                        control = { \"Freq\" = 6000.0 \"Q\" = 0.7071 \"Gain\" = -2.00 }"));
        assert!(toned_conf.contains("name  = tone_tilt_low\n                        label = bq_lowshelf\n                        control = { \"Freq\" = 1000.0 \"Q\" = 0.5000 \"Gain\" = -1.50 }"));
        assert!(toned_conf.contains("name  = tone_tilt_high\n                        label = bq_highshelf\n                        control = { \"Freq\" = 1000.0 \"Q\" = 0.5000 \"Gain\" = 1.50 }"));
        assert!(toned_conf.contains("{ output = \"eq_band_10:Out\" input = \"tone_bass:In\" }"));
        assert!(toned_conf.contains("{ output = \"tone_bass:Out\" input = \"tone_treble:In\" }"));
        assert!(
            toned_conf.contains("{ output = \"tone_treble:Out\" input = \"tone_tilt_low:In\" }")
        );
        assert!(
            toned_conf.contains("{ output = \"tone_tilt_low:Out\" input = \"tone_tilt_high:In\" }")
        );
        assert!(toned_conf.contains("outputs = [ \"tone_tilt_high:Out\" ]"));

        // Changing tone values while staying active keeps topology equal (allows live pw-cli updates)
        let mut toned_tweaked = toned.clone();
        toned_tweaked.set_tone_bass(6.0);
        assert_eq!(toned_topo, topology_for_params(&toned_tweaked));

        // Bypassing disables tone_active topology
        let mut bypassed = toned;
        bypassed.enabled = false;
        assert!(!topology_for_params(&bypassed).tone_active);
    }
}
