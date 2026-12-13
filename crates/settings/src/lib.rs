use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use aura_dsp::{EqParameters, TestSignalKind};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::warn;

pub const DEFAULT_WINDOW_WIDTH: f32 = 1100.0;
pub const DEFAULT_WINDOW_HEIGHT: f32 = 680.0;
pub const DEFAULT_SPECTRUM_SMOOTHING: f32 = 0.65;
pub const MIN_SPECTRUM_SMOOTHING: f32 = 0.20;
pub const MAX_SPECTRUM_SMOOTHING: f32 = 0.90;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("TOML serialization error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    En,
    Th,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpectrumSource {
    #[default]
    Off,
    LiveMonitor,
    DspTestSignal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EqViewMode {
    Graphic,
    #[default]
    Parametric,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AppTheme {
    #[default]
    DarkStudio,
    StudioLight,
    MidnightConsole,
    AnalogWarm,
    System,
}

impl AppTheme {
    pub const ALL: [Self; 5] = [
        Self::DarkStudio,
        Self::StudioLight,
        Self::MidnightConsole,
        Self::AnalogWarm,
        Self::System,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GraphDbRange {
    #[default]
    Standard15,
    Precision6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpectrumStyle {
    #[default]
    SmoothGradient,
    RtaBars,
    LedMatrix,
    MinimalLine,
}

impl SpectrumStyle {
    pub const ALL: [Self; 4] = [
        Self::SmoothGradient,
        Self::RtaBars,
        Self::LedMatrix,
        Self::MinimalLine,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpectrumTilt {
    Flat0,
    #[default]
    Pink3,
    Studio45,
}

impl SpectrumTilt {
    pub const ALL: [Self; 3] = [Self::Flat0, Self::Pink3, Self::Studio45];

    #[must_use]
    pub const fn db_per_octave(self) -> f32 {
        match self {
            Self::Flat0 => 0.0,
            Self::Pink3 => 3.0,
            Self::Studio45 => 4.5,
        }
    }
}

const fn default_true() -> bool {
    true
}

const fn default_spectrum_smoothing() -> f32 {
    DEFAULT_SPECTRUM_SMOOTHING
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub language: Language,
    pub theme: AppTheme,
    pub selected_device_id: Option<String>,
    pub active_preset: String,
    pub eq: EqParameters,
    pub window_width: f32,
    pub window_height: f32,
    pub auto_apply_to_system: bool,
    pub spectrum_source: SpectrumSource,
    pub show_config_preview: bool,
    pub eq_view_mode: EqViewMode,
    #[serde(default)]
    pub device_profiles: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub auto_switch_device_profile: bool,
    #[serde(default)]
    pub graph_db_range: GraphDbRange,
    #[serde(default = "default_true")]
    pub spectrum_peak_hold: bool,
    #[serde(default)]
    pub test_signal_kind: TestSignalKind,
    #[serde(default)]
    pub lock_master_tone: bool,
    #[serde(default)]
    pub spectrum_style: SpectrumStyle,
    #[serde(default)]
    pub spectrum_tilt: SpectrumTilt,
    #[serde(default = "default_spectrum_smoothing")]
    pub spectrum_smoothing: f32,
    #[serde(default = "default_true")]
    pub show_freq_zones: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::En,
            theme: AppTheme::DarkStudio,
            selected_device_id: None,
            active_preset: "Flat".to_string(),
            eq: EqParameters::flat(),
            window_width: DEFAULT_WINDOW_WIDTH,
            window_height: DEFAULT_WINDOW_HEIGHT,
            auto_apply_to_system: false,
            spectrum_source: SpectrumSource::Off,
            show_config_preview: false,
            eq_view_mode: EqViewMode::Parametric,
            device_profiles: BTreeMap::new(),
            auto_switch_device_profile: true,
            graph_db_range: GraphDbRange::Standard15,
            spectrum_peak_hold: true,
            test_signal_kind: TestSignalKind::PinkNoise,
            lock_master_tone: false,
            spectrum_style: SpectrumStyle::SmoothGradient,
            spectrum_tilt: SpectrumTilt::Pink3,
            spectrum_smoothing: DEFAULT_SPECTRUM_SMOOTHING,
            show_freq_zones: true,
        }
    }
}

impl AppSettings {
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.eq = self.eq.sanitized();
        if !self.window_width.is_finite() || self.window_width < 800.0 {
            self.window_width = DEFAULT_WINDOW_WIDTH;
        }
        if !self.window_height.is_finite() || self.window_height < 520.0 {
            self.window_height = DEFAULT_WINDOW_HEIGHT;
        }
        if !self.spectrum_smoothing.is_finite() {
            self.spectrum_smoothing = DEFAULT_SPECTRUM_SMOOTHING;
        } else {
            self.spectrum_smoothing = self
                .spectrum_smoothing
                .clamp(MIN_SPECTRUM_SMOOTHING, MAX_SPECTRUM_SMOOTHING);
        }
        if self.active_preset.trim().is_empty() {
            self.active_preset = "Flat".to_string();
        }
        let cleaned_profiles: BTreeMap<String, String> = self
            .device_profiles
            .into_iter()
            .filter_map(|(dev, preset)| {
                let k = dev.trim();
                let v = preset.trim();
                if k.is_empty() || v.is_empty() {
                    None
                } else {
                    Some((k.to_string(), v.to_string()))
                }
            })
            .collect();
        self.device_profiles = cleaned_profiles;
        self
    }

    pub fn bind_device_profile(
        &mut self,
        device_id: impl Into<String>,
        preset_name: impl Into<String>,
    ) {
        let dev = device_id.into();
        let preset = preset_name.into();
        let dev_trimmed = dev.trim();
        let preset_trimmed = preset.trim();
        if !dev_trimmed.is_empty() && !preset_trimmed.is_empty() {
            self.device_profiles
                .insert(dev_trimmed.to_string(), preset_trimmed.to_string());
        }
    }

    pub fn unbind_device_profile(&mut self, device_id: &str) -> bool {
        self.device_profiles.remove(device_id.trim()).is_some()
    }

    #[must_use]
    pub fn profile_for_device(&self, device_id: &str) -> Option<&str> {
        self.device_profiles
            .get(device_id.trim())
            .map(String::as_str)
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    #[must_use]
    pub fn default_path() -> PathBuf {
        if let Some(proj) = ProjectDirs::from("io", "AuraEQ", "AuraEQ") {
            proj.config_dir().join("settings.toml")
        } else {
            PathBuf::from("settings.toml")
        }
    }

    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads settings from disk. Returns safe defaults without panicking if the file
    /// does not exist or cannot be parsed.
    #[must_use]
    pub fn load(&self) -> AppSettings {
        if !self.path.exists() {
            return AppSettings::default();
        }

        let raw = match fs::read_to_string(&self.path) {
            Ok(content) => content,
            Err(err) => {
                warn!(
                    path = %self.path.display(),
                    error = %err,
                    "failed to read settings file; falling back to defaults"
                );
                return AppSettings::default();
            }
        };

        match toml::from_str::<AppSettings>(&raw) {
            Ok(settings) => settings.sanitized(),
            Err(err) => {
                warn!(
                    path = %self.path.display(),
                    error = %err,
                    "settings file is corrupted; falling back to defaults"
                );
                AppSettings::default()
            }
        }
    }

    /// Atomically saves settings by writing a temporary sibling file and renaming it into place.
    pub fn save(&self, settings: &AppSettings) -> Result<(), SettingsError> {
        let clean = settings.clone().sanitized();
        let serialized = toml::to_string_pretty(&clean)?;

        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.toml");
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = parent.join(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));

        fs::write(&tmp_path, serialized)?;
        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(SettingsError::Io(err));
        }

        Ok(())
    }

    pub fn export_json(settings: &AppSettings) -> Result<String, SettingsError> {
        let clean = settings.clone().sanitized();
        Ok(serde_json::to_string_pretty(&clean)?)
    }

    pub fn import_json(json: &str) -> Result<AppSettings, SettingsError> {
        let parsed: AppSettings = serde_json::from_str(json)?;
        Ok(parsed.sanitized())
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn default_settings_are_safe() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.language, Language::En);
        assert_eq!(defaults.theme, AppTheme::DarkStudio);
        assert_eq!(defaults.spectrum_source, SpectrumSource::Off);
        assert_eq!(defaults.eq_view_mode, EqViewMode::Parametric);
        assert!(!defaults.auto_apply_to_system);
        assert_eq!(defaults.window_width, 1100.0);
        assert_eq!(defaults.window_height, 680.0);
        assert_eq!(defaults.active_preset, "Flat");
    }

    #[test]
    fn roundtrip_atomic_save_and_load() {
        let tmp = TempDir::new().expect("tempdir");
        let store = SettingsStore::new(tmp.path().join("nested").join("settings.toml"));

        assert_eq!(store.load(), AppSettings::default());

        let mut settings = AppSettings {
            language: Language::Th,
            selected_device_id: Some("alsa_output.usb-dac.analog-stereo".to_string()),
            active_preset: "Rock".to_string(),
            window_width: 1280.0,
            window_height: 760.0,
            auto_apply_to_system: false,
            spectrum_source: SpectrumSource::DspTestSignal,
            show_config_preview: true,
            ..AppSettings::default()
        };
        settings.eq.set_preamp(-3.0);
        settings.eq.set_band_gain(0, 4.5);
        settings.eq.set_band_gain(9, 2.5);

        store.save(&settings).expect("atomic save should succeed");
        assert!(store.path().exists());

        let loaded = store.load();
        assert_eq!(loaded, settings);
    }

    #[test]
    fn corrupt_settings_file_falls_back_to_defaults() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("settings.toml");
        fs::write(&path, "this is not valid = [ toml !!!").expect("write corrupt file");

        let store = SettingsStore::new(path);
        let loaded = store.load();
        assert_eq!(loaded, AppSettings::default());
    }

    #[test]
    fn json_export_and_import_roundtrip() {
        let mut settings = AppSettings {
            language: Language::Th,
            active_preset: "Jazz".to_string(),
            spectrum_source: SpectrumSource::LiveMonitor,
            ..AppSettings::default()
        };
        settings.eq.set_band_gain(5, 3.0);

        let json = SettingsStore::export_json(&settings).expect("export json");
        let imported = SettingsStore::import_json(&json).expect("import json");
        assert_eq!(imported, settings);
    }

    #[test]
    fn legacy_settings_toml_without_eq_view_mode_defaults_to_parametric() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("settings.toml");
        let legacy_toml = r#"
language = "En"
active_preset = "Rock"
window_width = 1200.0
window_height = 700.0
auto_apply_to_system = false
spectrum_source = "Off"
show_config_preview = false

[eq]
preamp_db = -3.5
gains_db = [4.0, 3.0, 1.5, -0.5, -1.0, 0.5, 2.0, 3.5, 4.0, 3.0]
q_factors = [1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414, 1.414]
enabled = true
limiter_enabled = true
"#;
        fs::write(&path, legacy_toml).expect("write legacy settings");

        let store = SettingsStore::new(path);
        let loaded = store.load();
        assert_eq!(loaded.active_preset, "Rock");
        assert_eq!(loaded.eq_view_mode, EqViewMode::Parametric);
        assert_eq!(loaded.eq.freqs_hz, aura_dsp::BAND_FREQUENCIES);
        assert_eq!(loaded.eq.filter_kinds, aura_dsp::DEFAULT_BAND_FILTER_KINDS);
        assert!(!loaded.eq.hpf_enabled);
        assert!(!loaded.eq.lpf_enabled);
    }

    #[test]
    fn legacy_settings_toml_without_theme_defaults_to_dark_studio() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("settings.toml");
        let legacy_toml = r#"
language = "En"
active_preset = "Flat"
window_width = 1100.0
window_height = 680.0
auto_apply_to_system = false
spectrum_source = "Off"
show_config_preview = false
eq_view_mode = "Parametric"
"#;
        fs::write(&path, legacy_toml).expect("write legacy settings without theme");

        let store = SettingsStore::new(path);
        let loaded = store.load();
        assert_eq!(loaded.theme, AppTheme::DarkStudio);
    }

    #[test]
    fn roundtrip_preserves_all_app_theme_variants() {
        let tmp = TempDir::new().expect("tempdir");
        let store = SettingsStore::new(tmp.path().join("settings.toml"));

        for theme in [
            AppTheme::StudioLight,
            AppTheme::MidnightConsole,
            AppTheme::AnalogWarm,
            AppTheme::System,
        ] {
            let settings = AppSettings {
                theme,
                ..AppSettings::default()
            };
            store.save(&settings).expect("save settings with theme");
            let loaded = store.load();
            assert_eq!(loaded.theme, theme, "theme roundtrip failed for {theme:?}");
        }
    }

    #[test]
    fn v0_2_fields_roundtrip_and_legacy_toml_migrates_cleanly() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("settings.toml");

        // Legacy v0.1.x TOML without any v0.2.0 fields
        let legacy = r#"
language = "En"
theme = "DarkStudio"
active_preset = "Flat"
window_width = 1100.0
window_height = 680.0
auto_apply_to_system = false
spectrum_source = "Off"
show_config_preview = false
eq_view_mode = "Parametric"
"#;
        fs::write(&path, legacy).expect("write legacy settings");
        let store = SettingsStore::new(path);
        let migrated = store.load();
        assert!(migrated.device_profiles.is_empty());
        assert!(migrated.auto_switch_device_profile);
        assert_eq!(migrated.graph_db_range, GraphDbRange::Standard15);
        assert!(migrated.spectrum_peak_hold);
        assert_eq!(migrated.test_signal_kind, TestSignalKind::PinkNoise);
        assert_eq!(migrated.eq.balance, 0.0);
        assert!(!migrated.lock_master_tone);
        assert_eq!(migrated.eq.tone_bass_db, 0.0);
        assert_eq!(migrated.eq.tone_treble_db, 0.0);
        assert_eq!(migrated.eq.tone_tilt_db, 0.0);

        // Save all new v0.2.0 fields + device profile bindings
        let mut custom = AppSettings {
            auto_switch_device_profile: false,
            graph_db_range: GraphDbRange::Precision6,
            spectrum_peak_hold: false,
            test_signal_kind: TestSignalKind::WhiteNoise,
            lock_master_tone: true,
            ..AppSettings::default()
        };
        custom.eq.set_balance(-0.35);
        custom.eq.set_tone_bass(3.5);
        custom.eq.set_tone_treble(-1.5);
        custom.eq.set_tone_tilt(2.0);
        custom.bind_device_profile("alsa_output.usb-dac.stereo", "Studio Shelf Tilt");
        custom.bind_device_profile("   ", "Ignored");
        custom.bind_device_profile("valid_dev", "   ");
        custom
            .device_profiles
            .insert("".to_string(), "BlankKey".to_string());

        assert_eq!(
            custom.profile_for_device("alsa_output.usb-dac.stereo"),
            Some("Studio Shelf Tilt")
        );

        store.save(&custom).expect("save v0.2 settings");
        let reloaded = store.load();
        assert!(!reloaded.auto_switch_device_profile);
        assert_eq!(reloaded.graph_db_range, GraphDbRange::Precision6);
        assert!(!reloaded.spectrum_peak_hold);
        assert_eq!(reloaded.test_signal_kind, TestSignalKind::WhiteNoise);
        assert!((reloaded.eq.balance - (-0.35)).abs() < 1e-5);
        assert!(reloaded.lock_master_tone);
        assert!((reloaded.eq.tone_bass_db - 3.5).abs() < 1e-5);
        assert!((reloaded.eq.tone_treble_db - (-1.5)).abs() < 1e-5);
        assert!((reloaded.eq.tone_tilt_db - 2.0).abs() < 1e-5);
        assert_eq!(reloaded.device_profiles.len(), 1);
        assert_eq!(
            reloaded.profile_for_device("alsa_output.usb-dac.stereo"),
            Some("Studio Shelf Tilt")
        );

        let mut unbound = reloaded;
        assert!(unbound.unbind_device_profile("alsa_output.usb-dac.stereo"));
        assert!(!unbound.unbind_device_profile("alsa_output.usb-dac.stereo"));
        assert!(
            unbound
                .profile_for_device("alsa_output.usb-dac.stereo")
                .is_none()
        );
    }

    #[test]
    fn spectrum_visual_settings_migrate_cleanly_and_roundtrip() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("settings.toml");

        // Legacy TOML missing spectrum_style, spectrum_tilt, spectrum_smoothing, show_freq_zones
        let legacy = r#"
language = "En"
theme = "DarkStudio"
active_preset = "Flat"
window_width = 1100.0
window_height = 680.0
auto_apply_to_system = false
spectrum_source = "DspTestSignal"
show_config_preview = false
eq_view_mode = "Parametric"
"#;
        fs::write(&path, legacy).expect("write legacy settings");
        let store = SettingsStore::new(path);
        let migrated = store.load();
        assert_eq!(migrated.spectrum_style, SpectrumStyle::SmoothGradient);
        assert_eq!(migrated.spectrum_tilt, SpectrumTilt::Pink3);
        assert!((migrated.spectrum_smoothing - DEFAULT_SPECTRUM_SMOOTHING).abs() < 1e-6);
        assert!(migrated.show_freq_zones);

        // Verify tilt slopes
        assert_eq!(SpectrumTilt::Flat0.db_per_octave(), 0.0);
        assert_eq!(SpectrumTilt::Pink3.db_per_octave(), 3.0);
        assert_eq!(SpectrumTilt::Studio45.db_per_octave(), 4.5);

        // Roundtrip all styles, tilts, smoothing, and show_freq_zones = false
        for style in SpectrumStyle::ALL {
            for tilt in SpectrumTilt::ALL {
                let settings = AppSettings {
                    spectrum_style: style,
                    spectrum_tilt: tilt,
                    spectrum_smoothing: 0.35,
                    show_freq_zones: false,
                    ..AppSettings::default()
                };
                store.save(&settings).expect("save spectrum settings");
                let loaded = store.load();
                assert_eq!(loaded.spectrum_style, style);
                assert_eq!(loaded.spectrum_tilt, tilt);
                assert!((loaded.spectrum_smoothing - 0.35).abs() < 1e-6);
                assert!(!loaded.show_freq_zones);
            }
        }

        // Sanitization clamps out-of-range and non-finite smoothing
        let low = AppSettings {
            spectrum_smoothing: -5.0,
            ..AppSettings::default()
        }
        .sanitized();
        assert!((low.spectrum_smoothing - MIN_SPECTRUM_SMOOTHING).abs() < 1e-6);

        let high = AppSettings {
            spectrum_smoothing: 99.0,
            ..AppSettings::default()
        }
        .sanitized();
        assert!((high.spectrum_smoothing - MAX_SPECTRUM_SMOOTHING).abs() < 1e-6);

        let nan = AppSettings {
            spectrum_smoothing: f32::NAN,
            ..AppSettings::default()
        }
        .sanitized();
        assert!((nan.spectrum_smoothing - DEFAULT_SPECTRUM_SMOOTHING).abs() < 1e-6);
    }
}
