use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use aura_dsp::EqParameters;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::warn;

pub const DEFAULT_WINDOW_WIDTH: f32 = 1100.0;
pub const DEFAULT_WINDOW_HEIGHT: f32 = 680.0;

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
        if self.active_preset.trim().is_empty() {
            self.active_preset = "Flat".to_string();
        }
        self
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
}
