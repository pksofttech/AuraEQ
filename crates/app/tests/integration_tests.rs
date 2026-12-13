//! End-to-end workspace integration tests for AuraEQ.
//!
//! All filesystem operations use isolated `tempfile::TempDir` paths and never touch
//! real system audio configuration files.

use std::f32::consts::TAU;
use std::fs;

use aura_audio_core::{AURA_SINK_NODE_NAME, AudioBackend, AudioError};
use aura_backend_linux::{AURAEQ_CONF_FILENAME, PipeWireBackend};
use aura_backend_windows::{
    APO_MAIN_CONFIG, AURAEQ_APO_FILENAME, EqualizerApoBackend, INCLUDE_DIRECTIVE,
};
use aura_dsp::{
    BAND_COUNT, DEFAULT_FFT_SIZE, EqParameters, GraphicEqualizer, MIN_SPECTRUM_DB,
    SpectrumAnalyzer, TestSignalKind,
};
use aura_presets::PresetManager;
use aura_settings::{AppSettings, GraphDbRange, Language, SettingsStore, SpectrumSource};
use tempfile::TempDir;

#[test]
fn end_to_end_preset_dsp_fft_and_settings_persistence() {
    let tmp = TempDir::new().expect("tempdir");
    let presets = PresetManager::new(tmp.path().join("presets"));

    // 1. Load the built-in "Bass Boost" preset and convert to EqParameters.
    let bass_boost = presets
        .find("Bass Boost")
        .expect("built-in Bass Boost preset must exist");
    let params = bass_boost.to_eq_parameters(true, true);
    assert!(params.gains_db[0] > 4.0, "Bass Boost must boost 31 Hz");
    assert!(
        params.preamp_db < 0.0,
        "Bass Boost should apply headroom preamp"
    );

    // 2. Process stereo audio and verify frequency response curve matches expected boost shape.
    let sr = 48_000.0_f32;
    let mut eq = GraphicEqualizer::with_params(sr, params.clone());
    let curve = eq.sample_frequency_curve(128, 20.0, 20_000.0);
    assert_eq!(curve.len(), 128);
    assert!(curve.iter().all(|(f, db)| f.is_finite() && db.is_finite()));

    let resp_31 = eq.frequency_response_db(31.0);
    let resp_1k = eq.frequency_response_db(1000.0);
    assert!(
        resp_31 > resp_1k + 3.0,
        "expected Bass Boost 31 Hz ({resp_31} dB) to be significantly above 1 kHz ({resp_1k} dB)"
    );

    // 3. Process a 1 kHz stereo sine wave through the equalizer and verify FFT spectrum peak.
    let total_frames = DEFAULT_FFT_SIZE * 2;
    let mut interleaved = vec![0.0_f32; total_frames * 2];
    for frame_idx in 0..total_frames {
        let s = 0.5 * (TAU * 1000.0 * frame_idx as f32 / sr).sin();
        interleaved[frame_idx * 2] = s;
        interleaved[frame_idx * 2 + 1] = s;
    }
    eq.process_interleaved_stereo(&mut interleaved);
    assert!(interleaved.iter().all(|s| s.is_finite() && s.abs() <= 1.0));

    let mono: Vec<f32> = interleaved
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| 0.5 * (f[0] + f[1]))
        .collect();

    let mut analyzer = SpectrumAnalyzer::new();
    analyzer.set_smoothing(0.0);
    analyzer.push_samples(&mono);
    let bands = analyzer.compute_bands(sr).to_vec();
    let freqs = analyzer.band_frequencies();
    let (peak_idx, &peak_db) = bands
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .expect("spectrum bands non-empty");
    assert!(
        (freqs[peak_idx] - 1000.0).abs() < 120.0,
        "expected FFT peak near 1000 Hz, got {} Hz ({peak_db} dB)",
        freqs[peak_idx]
    );
    assert!(peak_db > -20.0);

    // 4. Save and reload AppSettings atomically in TempDir.
    let store = SettingsStore::new(tmp.path().join("settings.toml"));
    let settings = AppSettings {
        language: Language::Th,
        selected_device_id: Some("alsa_output.pci-0000_00_1f.3.analog-stereo".to_string()),
        active_preset: bass_boost.name.clone(),
        eq: params,
        window_width: 1200.0,
        window_height: 720.0,
        auto_apply_to_system: false,
        spectrum_source: SpectrumSource::DspTestSignal,
        show_config_preview: false,
        ..AppSettings::default()
    };
    store.save(&settings).expect("save settings");
    let reloaded = store.load();
    assert_eq!(reloaded, settings);
}

#[test]
fn linux_pipewire_end_to_end_apply_bypass_restore_in_tempdir() {
    let tmp = TempDir::new().expect("tempdir");
    let config_dir = tmp.path().join("pipewire.conf.d");
    let backup_dir = tmp.path().join("backups");

    let mut backend = PipeWireBackend::with_paths(config_dir.clone(), backup_dir, true);
    let presets = PresetManager::new(tmp.path().join("presets"));
    let rock = presets.find("Rock").expect("Rock preset");
    let params = rock.to_eq_parameters(true, true);
    let target = "alsa_output.pci-0000_00_1f.3.analog-stereo";

    // Preview config before touching disk
    let preview = backend
        .preview_config(&params, Some(target))
        .expect("preview_config should succeed");
    assert!(preview.contains("auraeq_sink"));
    assert!(preview.contains(target));
    assert!(!config_dir.exists());

    // Apply EQ (creates backup first, then writes 99-auraeq-filter-chain.conf)
    let backup = backend
        .apply_eq(&params, Some(target))
        .expect("apply_eq should succeed");
    let conf_path = config_dir.join(AURAEQ_CONF_FILENAME);
    assert!(conf_path.is_file());
    assert!(backend.status().applied);
    assert!(!backend.status().bypassed);

    // Bypass sets all band gains to 0.00 dB and unity preamp
    backend.bypass(true).expect("bypass(true) should succeed");
    assert!(backend.status().bypassed);
    let bypassed_text = fs::read_to_string(&conf_path).expect("read bypassed conf");
    assert_eq!(bypassed_text.matches("\"Gain\" = 0.00").count(), BAND_COUNT);

    // Restore returns directory to clean state (removes file since existed == false)
    backend
        .restore_system_config(&backup)
        .expect("restore_system_config should succeed");
    assert!(!conf_path.exists());
    assert!(!backend.status().applied);
}

#[test]
fn windows_equalizer_apo_end_to_end_preserves_user_config_and_restores_exact_bytes() {
    let tmp = TempDir::new().expect("tempdir");
    let apo_dir = tmp.path().join("EqualizerAPO").join("config");
    let backup_dir = tmp.path().join("backups");
    fs::create_dir_all(&apo_dir).expect("create temp apo dir");

    let main_config_path = apo_dir.join(APO_MAIN_CONFIG);
    let auraeq_path = apo_dir.join(AURAEQ_APO_FILENAME);
    let original_user_config =
        "# User room EQ\r\nPreamp: -1.5 dB\r\nInclude: custom_speakers.txt\r\n";
    fs::write(&main_config_path, original_user_config).expect("write pre-existing config.txt");

    let mut backend = EqualizerApoBackend::with_paths(apo_dir, backup_dir);
    let presets = PresetManager::new(tmp.path().join("presets"));
    let vocal = presets.find("Vocal Clarity").expect("Vocal Clarity preset");
    let params = vocal.to_eq_parameters(true, true);
    let target = "Headphones (USB Audio DAC)";

    // Apply EQ -> preserves existing user rules and appends Include: auraeq.txt
    let backup = backend
        .apply_eq(&params, Some(target))
        .expect("apply_eq should succeed");
    let applied_main = fs::read_to_string(&main_config_path).expect("read updated config.txt");
    assert!(applied_main.contains("Preamp: -1.5 dB"));
    assert!(applied_main.contains("Include: custom_speakers.txt"));
    assert!(applied_main.contains(INCLUDE_DIRECTIVE));

    let applied_aura = fs::read_to_string(&auraeq_path).expect("read auraeq.txt");
    assert!(applied_aura.contains(&format!("Device: {target}")));
    assert!(applied_aura.contains("Filter 6: ON PK Fc 1000 Hz"));

    // Bypass -> flat passthrough
    backend.bypass(true).expect("bypass(true) should succeed");
    assert!(backend.status().bypassed);
    let bypassed_aura = fs::read_to_string(&auraeq_path).expect("read bypassed auraeq.txt");
    assert!(bypassed_aura.contains("Preamp: 0.0 dB"));
    assert!(!bypassed_aura.contains("Filter "));

    // Restore -> config.txt matches original byte-for-byte and auraeq.txt is removed
    backend
        .restore_system_config(&backup)
        .expect("restore_system_config should succeed");
    let restored_bytes = fs::read(&main_config_path).expect("read restored config.txt");
    assert_eq!(restored_bytes, original_user_config.as_bytes());
    assert!(!auraeq_path.exists());
}

#[test]
fn both_os_backends_reject_auraeq_virtual_sink_feedback_loop() {
    let tmp = TempDir::new().expect("tempdir");

    let mut linux_backend = PipeWireBackend::with_paths(
        tmp.path().join("pw_conf"),
        tmp.path().join("pw_backups"),
        true,
    );
    let linux_err = linux_backend
        .apply_eq(&EqParameters::flat(), Some(AURA_SINK_NODE_NAME))
        .expect_err("PipeWireBackend must reject targeting auraeq_sink");
    assert!(matches!(linux_err, AudioError::FeedbackLoopDetected(_)));

    let mut windows_backend = EqualizerApoBackend::with_paths(
        tmp.path().join("apo_conf"),
        tmp.path().join("apo_backups"),
    );
    let windows_err = windows_backend
        .apply_eq(&EqParameters::flat(), Some("AuraEQ Virtual Sink"))
        .expect_err("EqualizerApoBackend must reject targeting AuraEQ virtual sink");
    assert!(matches!(windows_err, AudioError::FeedbackLoopDetected(_)));
}

#[test]
fn end_to_end_v020_autoeq_device_profiles_balance_rms_and_persistent_backups() {
    let tmp = TempDir::new().expect("tempdir");

    // 1. AutoEQ .txt import -> EqParameters -> GraphicEqualizer response + balance + RMS + peak-hold
    let mut presets = PresetManager::new(tmp.path().join("presets"));
    let autoeq_profile = "\
# Sennheiser HD 650 (oratory1990)
Preamp: -5.5 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.71
Filter 2: ON PK Fc 1000 Hz Gain -2.0 dB Q 1.41
Filter 3: ON HSC Fc 10000 Hz Gain 2.5 dB Q 0.70
";
    let imported = presets
        .import_auto_format("HD 650 Harman", autoeq_profile)
        .expect("import AutoEQ .txt via auto format");
    assert_eq!(imported.name, "HD 650 Harman");

    let mut params = imported.to_eq_parameters(true, true);
    params.set_balance(-0.5); // Left 1.0, Right 0.5 (-6.02 dB)

    let sr = 48_000.0_f32;
    let mut eq = GraphicEqualizer::with_params(sr, params.clone());
    assert!(
        eq.frequency_response_db(60.0) > eq.frequency_response_db(1000.0) + 5.0,
        "AutoEQ low shelf boost should sit well above 1 kHz dip"
    );

    // Warm up IIR filter state before steady-state Peak vs RMS measurement
    for n in 0..1024 {
        let s = 0.5 * (TAU * 1000.0 * n as f32 / sr).sin();
        let _ = eq.process_stereo_sample(s, s);
    }
    eq.reset_meters();

    let frames = 4800;
    let mut stereo = vec![0.0_f32; frames * 2];
    for n in 0..frames {
        let s = 0.5 * (TAU * 1000.0 * (n + 1024) as f32 / sr).sin();
        stereo[n * 2] = s;
        stereo[n * 2 + 1] = s;
    }
    eq.process_interleaved_stereo(&mut stereo);
    let snap = eq.meter_snapshot();
    assert!(
        ((snap.peak_left_db - snap.rms_left_db) - 3.01).abs() < 0.25,
        "sine wave crest factor should be ~3.01 dB, got {}",
        snap.peak_left_db - snap.rms_left_db
    );
    assert!(
        ((snap.rms_left_db - snap.rms_right_db) - 6.02).abs() < 0.25,
        "balance -0.5 should attenuate right channel by ~6.02 dB, got {}",
        snap.rms_left_db - snap.rms_right_db
    );

    let mono: Vec<f32> = stereo
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| 0.5 * (f[0] + f[1]))
        .collect();
    let mut analyzer = SpectrumAnalyzer::new();
    analyzer.set_smoothing(0.0);
    analyzer.set_peak_decay(2.0);
    analyzer.push_samples(&mono);
    let _ = analyzer.compute_bands(sr);
    let peak_before = analyzer
        .peak_hold_db()
        .iter()
        .copied()
        .fold(MIN_SPECTRUM_DB, f32::max);
    assert!(peak_before > -25.0);

    analyzer.push_samples(&vec![0.0_f32; DEFAULT_FFT_SIZE]);
    let _ = analyzer.compute_bands(sr);
    let peak_after = analyzer
        .peak_hold_db()
        .iter()
        .copied()
        .fold(MIN_SPECTRUM_DB, f32::max);
    assert!(
        ((peak_before - peak_after) - 2.0).abs() < 0.05,
        "spectrum peak-hold should decay by 2.0 dB on silent frame, before={peak_before}, after={peak_after}"
    );

    // 2. Per-device profile + v0.2.0 settings persistence roundtrip
    let store = SettingsStore::new(tmp.path().join("settings.toml"));
    let mut settings = AppSettings {
        active_preset: imported.name.clone(),
        eq: params.clone(),
        graph_db_range: GraphDbRange::Precision6,
        test_signal_kind: TestSignalKind::WhiteNoise,
        spectrum_peak_hold: true,
        auto_switch_device_profile: true,
        ..AppSettings::default()
    };
    settings.bind_device_profile("alsa_output.usb-dac.analog-stereo", "HD 650 Harman");
    store.save(&settings).expect("save v0.2 settings");
    let reloaded_settings = store.load();
    assert_eq!(reloaded_settings, settings);
    assert_eq!(
        reloaded_settings.profile_for_device("alsa_output.usb-dac.analog-stereo"),
        Some("HD 650 Harman")
    );

    // 3. Persistent backup discovery & cross-restart restore on Linux PipeWireBackend
    let pw_conf_dir = tmp.path().join("pw_conf");
    let pw_backup_dir = tmp.path().join("pw_backups");
    {
        let mut pw = PipeWireBackend::with_paths(pw_conf_dir.clone(), pw_backup_dir.clone(), true);
        let _b1 = pw
            .apply_eq(&params, Some("alsa_output.usb-dac.analog-stereo"))
            .expect("pw apply 1");
        let _b2 = pw
            .apply_eq(&params, Some("alsa_output.usb-dac.analog-stereo"))
            .expect("pw apply 2");
        assert!(pw_conf_dir.join(AURAEQ_CONF_FILENAME).is_file());
    }
    // Fresh instance simulates app restart
    let mut pw_restarted = PipeWireBackend::with_paths(pw_conf_dir.clone(), pw_backup_dir, true);
    let pw_backups = pw_restarted.list_backups().expect("list pw backups");
    assert_eq!(pw_backups.len(), 2);
    assert!(pw_backups[0].created_at >= pw_backups[1].created_at);
    // Restore oldest backup (existed == false) -> cleanly removes drop-in conf
    pw_restarted
        .restore_system_config(&pw_backups[1])
        .expect("pw restore across restart");
    assert!(!pw_conf_dir.join(AURAEQ_CONF_FILENAME).exists());

    // 4. Persistent backup discovery & cross-restart restore on Windows EqualizerApoBackend
    let apo_dir = tmp.path().join("apo_conf");
    let apo_backup_dir = tmp.path().join("apo_backups");
    fs::create_dir_all(&apo_dir).expect("create apo dir");
    let original_apo = "# Original user config\nPreamp: -1.0 dB\n";
    fs::write(apo_dir.join(APO_MAIN_CONFIG), original_apo).expect("write original config.txt");
    {
        let mut apo = EqualizerApoBackend::with_paths(apo_dir.clone(), apo_backup_dir.clone());
        let _b1 = apo
            .apply_eq(&params, Some("Headphones (USB DAC)"))
            .expect("apo apply 1");
        let _b2 = apo
            .apply_eq(&params, Some("Headphones (USB DAC)"))
            .expect("apo apply 2");
        let aura_txt = fs::read_to_string(apo_dir.join(AURAEQ_APO_FILENAME)).unwrap();
        assert!(aura_txt.contains("Channel: L\nPreamp: 0.00 dB\nChannel: R\nPreamp: -6.02 dB"));
    }
    let mut apo_restarted = EqualizerApoBackend::with_paths(apo_dir.clone(), apo_backup_dir);
    let apo_backups = apo_restarted.list_backups().expect("list apo backups");
    assert_eq!(apo_backups.len(), 2);
    assert!(apo_backups[0].created_at >= apo_backups[1].created_at);
    apo_restarted
        .restore_system_config(&apo_backups[1])
        .expect("apo restore across restart");
    assert_eq!(
        fs::read_to_string(apo_dir.join(APO_MAIN_CONFIG)).unwrap(),
        original_apo
    );
    assert!(!apo_dir.join(AURAEQ_APO_FILENAME).exists());
}

#[test]
fn end_to_end_master_tone_layer_dsp_and_os_backends() {
    let tmp = TempDir::new().expect("tempdir");

    let mut params = EqParameters::flat();
    params.set_band_gain(5, 2.0); // Keep a 1 kHz band boost to verify layering
    params.set_tone_bass(5.0);
    params.set_tone_treble(-2.5);
    params.set_tone_tilt(2.0);

    // 1. GraphicEqualizer evaluates Master Tone layered above the 10-band EQ
    let eq = GraphicEqualizer::with_params(48_000.0, params.clone());
    assert!(eq.tone_frequency_response_db(40.0) > 2.0);
    assert!(eq.tone_frequency_response_db(1000.0).abs() < 0.25);
    assert!(
        (eq.frequency_response_db(1000.0) - (2.0 + eq.tone_frequency_response_db(1000.0))).abs()
            < 0.1
    );
    let tone_curve = eq.sample_tone_curve(64, 20.0, 20_000.0);
    assert_eq!(tone_curve.len(), 64);

    // 2. PipeWireBackend generates tone_bass / tone_treble / tone_tilt_low / tone_tilt_high
    let pw = PipeWireBackend::with_paths(
        tmp.path().join("pw_conf"),
        tmp.path().join("pw_backups"),
        true,
    );
    let pw_conf = pw
        .preview_config(&params, Some("alsa_output.usb-dac.analog-stereo"))
        .expect("PipeWire preview with Master Tone");
    assert!(pw_conf.contains("name  = tone_bass"));
    assert!(pw_conf.contains("name  = tone_treble"));
    assert!(pw_conf.contains("name  = tone_tilt_low"));
    assert!(pw_conf.contains("name  = tone_tilt_high"));
    assert!(pw_conf.contains("outputs = [ \"tone_tilt_high:Out\" ]"));

    // 3. EqualizerApoBackend emits Master Tone shelf filters after the 10 EQ bands
    let apo = EqualizerApoBackend::with_paths(
        tmp.path().join("apo_conf"),
        tmp.path().join("apo_backups"),
    );
    let apo_conf = apo
        .preview_config(&params, Some("Headphones (USB DAC)"))
        .expect("Equalizer APO preview with Master Tone");
    assert!(apo_conf.contains("Filter 11: ON LS Fc 105 Hz Gain 5.00 dB Q 0.707"));
    assert!(apo_conf.contains("Filter 12: ON HS Fc 6000 Hz Gain -2.50 dB Q 0.707"));
    assert!(apo_conf.contains("Filter 13: ON LS Fc 1000 Hz Gain -2.00 dB Q 0.500"));
    assert!(apo_conf.contains("Filter 14: ON HS Fc 1000 Hz Gain 2.00 dB Q 0.500"));
}
