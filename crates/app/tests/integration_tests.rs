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
use aura_dsp::{BAND_COUNT, DEFAULT_FFT_SIZE, EqParameters, GraphicEqualizer, SpectrumAnalyzer};
use aura_presets::PresetManager;
use aura_settings::{AppSettings, Language, SettingsStore, SpectrumSource};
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
