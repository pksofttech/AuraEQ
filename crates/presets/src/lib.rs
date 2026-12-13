pub mod autoeq;

use std::fs;
use std::path::{Path, PathBuf};

use aura_dsp::{
    BAND_COUNT, BAND_FREQUENCIES, DEFAULT_BAND_ENABLED, DEFAULT_BAND_FILTER_KINDS,
    DEFAULT_BAND_Q_FACTORS, DEFAULT_HPF_FREQ_HZ, DEFAULT_LPF_FREQ_HZ, EqParameters, FilterKind,
    HPF_MAX_HZ, HPF_MIN_HZ, LPF_MAX_HZ, LPF_MIN_HZ, MAX_BALANCE, MAX_FREQ_HZ, MAX_GAIN_DB,
    MAX_PREAMP_DB, MAX_Q, MAX_TILT_DB, MAX_TONE_DB, MIN_BALANCE, MIN_FREQ_HZ, MIN_GAIN_DB,
    MIN_PREAMP_DB, MIN_Q, MIN_TILT_DB, MIN_TONE_DB,
};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use autoeq::{export_autoeq_txt, parse_autoeq_txt};

#[derive(Debug, Error)]
pub enum PresetError {
    #[error("preset not found: '{0}'")]
    NotFound(String),

    #[error("preset name must not be empty")]
    EmptyName,

    #[error("built-in preset '{0}' cannot be modified or deleted")]
    ProtectedBuiltin(String),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("TOML serialization error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("TOML deserialization error: {0}")]
    TomlDeserialize(#[from] toml::de::Error),

    #[error("AutoEQ parse error: {0}")]
    AutoEqParse(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PresetCategory {
    Reference,
    Music,
    Voice,
    Gaming,
    #[default]
    Custom,
}

impl PresetCategory {
    pub const ALL: [Self; 5] = [
        Self::Reference,
        Self::Music,
        Self::Voice,
        Self::Gaming,
        Self::Custom,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub category: PresetCategory,
    pub description: String,
    pub preamp_db: f32,
    pub gains_db: [f32; BAND_COUNT],
    #[serde(default)]
    pub freqs_hz: Option<[f32; BAND_COUNT]>,
    #[serde(default)]
    pub q_factors: Option<[f32; BAND_COUNT]>,
    #[serde(default)]
    pub filter_kinds: Option<[FilterKind; BAND_COUNT]>,
    #[serde(default)]
    pub band_enabled: Option<[bool; BAND_COUNT]>,
    #[serde(default)]
    pub hpf_enabled: bool,
    #[serde(default)]
    pub hpf_freq_hz: Option<f32>,
    #[serde(default)]
    pub lpf_enabled: bool,
    #[serde(default)]
    pub lpf_freq_hz: Option<f32>,
    #[serde(default)]
    pub balance: f32,
    #[serde(default)]
    pub tone_bass_db: Option<f32>,
    #[serde(default)]
    pub tone_treble_db: Option<f32>,
    #[serde(default)]
    pub tone_tilt_db: Option<f32>,
    #[serde(default)]
    pub builtin: bool,
}

impl Preset {
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let mut gains_db = [0.0; BAND_COUNT];
        for (idx, &g) in self.gains_db.iter().enumerate() {
            gains_db[idx] = if g.is_finite() {
                g.clamp(MIN_GAIN_DB, MAX_GAIN_DB)
            } else {
                0.0
            };
        }
        let preamp_db = if self.preamp_db.is_finite() {
            self.preamp_db.clamp(MIN_PREAMP_DB, MAX_PREAMP_DB)
        } else {
            0.0
        };
        let freqs_hz = self.freqs_hz.map(|freqs| {
            let mut clean = BAND_FREQUENCIES;
            for (idx, &f) in freqs.iter().enumerate() {
                clean[idx] = if f.is_finite() {
                    f.clamp(MIN_FREQ_HZ, MAX_FREQ_HZ)
                } else {
                    BAND_FREQUENCIES[idx]
                };
            }
            clean
        });
        let q_factors = self.q_factors.map(|qs| {
            let mut clean = DEFAULT_BAND_Q_FACTORS;
            for (idx, &q) in qs.iter().enumerate() {
                clean[idx] = if q.is_finite() {
                    q.clamp(MIN_Q, MAX_Q)
                } else {
                    DEFAULT_BAND_Q_FACTORS[idx]
                };
            }
            clean
        });
        let hpf_freq_hz = self.hpf_freq_hz.map(|f| {
            if f.is_finite() {
                f.clamp(HPF_MIN_HZ, HPF_MAX_HZ)
            } else {
                DEFAULT_HPF_FREQ_HZ
            }
        });
        let lpf_freq_hz = self.lpf_freq_hz.map(|f| {
            if f.is_finite() {
                f.clamp(LPF_MIN_HZ, LPF_MAX_HZ)
            } else {
                DEFAULT_LPF_FREQ_HZ
            }
        });
        let balance = if self.balance.is_finite() {
            self.balance.clamp(MIN_BALANCE, MAX_BALANCE)
        } else {
            0.0
        };
        let tone_bass_db = self.tone_bass_db.map(|v| {
            if v.is_finite() {
                v.clamp(MIN_TONE_DB, MAX_TONE_DB)
            } else {
                0.0
            }
        });
        let tone_treble_db = self.tone_treble_db.map(|v| {
            if v.is_finite() {
                v.clamp(MIN_TONE_DB, MAX_TONE_DB)
            } else {
                0.0
            }
        });
        let tone_tilt_db = self.tone_tilt_db.map(|v| {
            if v.is_finite() {
                v.clamp(MIN_TILT_DB, MAX_TILT_DB)
            } else {
                0.0
            }
        });

        Self {
            name: self.name.trim().to_string(),
            category: self.category,
            description: self.description.clone(),
            preamp_db,
            gains_db,
            freqs_hz,
            q_factors,
            filter_kinds: self.filter_kinds,
            band_enabled: self.band_enabled,
            hpf_enabled: self.hpf_enabled,
            hpf_freq_hz,
            lpf_enabled: self.lpf_enabled,
            lpf_freq_hz,
            balance,
            tone_bass_db,
            tone_treble_db,
            tone_tilt_db,
            builtin: self.builtin,
        }
    }

    #[must_use]
    pub fn to_eq_parameters(&self, enabled: bool, limiter_enabled: bool) -> EqParameters {
        EqParameters {
            preamp_db: self.preamp_db,
            gains_db: self.gains_db,
            q_factors: self.q_factors.unwrap_or(DEFAULT_BAND_Q_FACTORS),
            freqs_hz: self.freqs_hz.unwrap_or(BAND_FREQUENCIES),
            filter_kinds: self.filter_kinds.unwrap_or(DEFAULT_BAND_FILTER_KINDS),
            band_enabled: self.band_enabled.unwrap_or(DEFAULT_BAND_ENABLED),
            hpf_enabled: self.hpf_enabled,
            hpf_freq_hz: self.hpf_freq_hz.unwrap_or(DEFAULT_HPF_FREQ_HZ),
            lpf_enabled: self.lpf_enabled,
            lpf_freq_hz: self.lpf_freq_hz.unwrap_or(DEFAULT_LPF_FREQ_HZ),
            balance: self.balance,
            tone_bass_db: self.tone_bass_db.unwrap_or(0.0),
            tone_treble_db: self.tone_treble_db.unwrap_or(0.0),
            tone_tilt_db: self.tone_tilt_db.unwrap_or(0.0),
            enabled,
            limiter_enabled,
        }
        .sanitized()
    }

    #[must_use]
    pub fn from_eq_parameters(
        name: impl Into<String>,
        category: PresetCategory,
        description: impl Into<String>,
        params: &EqParameters,
    ) -> Self {
        let clean = params.sanitized();
        let has_tone = clean.has_active_tone();
        Self {
            name: name.into().trim().to_string(),
            category,
            description: description.into(),
            preamp_db: clean.preamp_db,
            gains_db: clean.gains_db,
            freqs_hz: Some(clean.freqs_hz),
            q_factors: Some(clean.q_factors),
            filter_kinds: Some(clean.filter_kinds),
            band_enabled: Some(clean.band_enabled),
            hpf_enabled: clean.hpf_enabled,
            hpf_freq_hz: Some(clean.hpf_freq_hz),
            lpf_enabled: clean.lpf_enabled,
            lpf_freq_hz: Some(clean.lpf_freq_hz),
            balance: clean.balance,
            tone_bass_db: has_tone.then_some(clean.tone_bass_db),
            tone_treble_db: has_tone.then_some(clean.tone_treble_db),
            tone_tilt_db: has_tone.then_some(clean.tone_tilt_db),
            builtin: false,
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, PresetError> {
        Ok(serde_json::to_string_pretty(&self.sanitized())?)
    }

    pub fn to_toml_pretty(&self) -> Result<String, PresetError> {
        Ok(toml::to_string_pretty(&self.sanitized())?)
    }
}

fn builtin_preset(
    name: &str,
    category: PresetCategory,
    description: &str,
    preamp_db: f32,
    gains_db: [f32; BAND_COUNT],
) -> Preset {
    Preset {
        name: name.to_string(),
        category,
        description: description.to_string(),
        preamp_db,
        gains_db,
        freqs_hz: None,
        q_factors: None,
        filter_kinds: None,
        band_enabled: None,
        hpf_enabled: false,
        hpf_freq_hz: None,
        lpf_enabled: false,
        lpf_freq_hz: None,
        balance: 0.0,
        tone_bass_db: None,
        tone_treble_db: None,
        tone_tilt_db: None,
        builtin: true,
    }
}

/// Returns the 15 curated built-in AuraEQ presets.
#[must_use]
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        builtin_preset(
            "Flat",
            PresetCategory::Reference,
            "Neutral reference curve with 0 dB across all 10 bands.",
            0.0,
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ),
        builtin_preset(
            "Bass Boost",
            PresetCategory::Music,
            "Warm sub-bass and punchy low end with headroom compensation.",
            -6.0,
            [6.5, 7.5, 6.0, 3.0, -1.5, -2.0, -1.0, 0.5, 1.5, 2.0],
        ),
        builtin_preset(
            "Super Bass",
            PresetCategory::Music,
            "Heavy deep bass with clean headroom and gentle mid scoop for YouTube & music",
            -9.5,
            [10.0, 11.5, 10.5, 6.5, -3.0, -4.0, -3.0, -0.5, 1.5, 2.5],
        ),
        builtin_preset(
            "Warm Bass (Speakers)",
            PresetCategory::Music,
            "Punchy upper-bass boost tailored for laptop and desktop speakers",
            -7.5,
            [4.0, 8.5, 10.0, 7.5, -2.5, -3.0, -2.0, 0.5, 2.0, 2.5],
        ),
        builtin_preset(
            "Vocal Clarity",
            PresetCategory::Voice,
            "Enhances speech intelligibility and vocal presence for calls & podcasts.",
            -2.0,
            [-2.0, -1.5, -0.5, 1.0, 2.5, 3.5, 3.0, 2.0, 0.5, -0.5],
        ),
        builtin_preset(
            "Rock",
            PresetCategory::Music,
            "Energetic V-shaped punch for guitars, kick drums, and crisp cymbals.",
            -3.5,
            [4.0, 3.0, 1.5, -0.5, -1.0, 0.5, 2.0, 3.5, 4.0, 3.0],
        ),
        builtin_preset(
            "Electronic",
            PresetCategory::Music,
            "Deep sub extension with tight mid scoop and sparkling synth highs.",
            -4.5,
            [5.0, 4.0, 2.0, 0.0, -1.5, 0.0, 1.5, 3.0, 4.5, 4.0],
        ),
        builtin_preset(
            "Jazz",
            PresetCategory::Music,
            "Smooth upright bass warmth and silky brass/ride shimmer.",
            -2.0,
            [2.0, 1.5, 1.0, 1.5, 0.5, -0.5, 0.5, 1.5, 2.5, 2.0],
        ),
        builtin_preset(
            "Classical",
            PresetCategory::Music,
            "Natural concert hall air and subtle string presence.",
            -2.0,
            [1.5, 1.0, 0.0, 0.0, 0.0, 0.5, 1.0, 2.0, 2.5, 3.0],
        ),
        builtin_preset(
            "Acoustic",
            PresetCategory::Music,
            "Balanced body and crisp fingerpicked string articulation.",
            -2.5,
            [2.5, 2.0, 1.0, 0.5, 1.0, 1.5, 2.0, 2.5, 2.0, 1.5],
        ),
        builtin_preset(
            "Gaming",
            PresetCategory::Gaming,
            "Highlights footsteps and spatial cues while taming muddy explosions.",
            -3.0,
            [1.5, 0.5, -1.0, -1.0, 0.5, 2.0, 3.5, 4.0, 3.0, 1.5],
        ),
        builtin_preset(
            "Late Night",
            PresetCategory::Voice,
            "Gentle low-volume loudness contour with tamed sub-bass rumble.",
            -1.5,
            [-2.5, 1.0, 1.5, 1.0, 0.5, 1.5, 2.0, 1.5, 0.5, -1.0],
        ),
        Preset {
            hpf_enabled: true,
            hpf_freq_hz: Some(90.0),
            ..builtin_preset(
                "Broadcast / Podcast HPF",
                PresetCategory::Voice,
                "Clean broadcast voice contour with 90 Hz rumble high-pass filter.",
                -2.0,
                [-2.0, -1.0, -1.5, -1.0, 1.0, 2.0, 2.5, 1.5, -1.5, 0.5],
            )
        },
        builtin_preset(
            "Studio Shelf Tilt",
            PresetCategory::Reference,
            "Gentle warm low-shelf and silky high-shelf studio tonal balance.",
            -2.5,
            [2.5, 0.5, 0.0, -0.5, 0.0, 0.0, 0.5, 0.5, 1.0, 2.0],
        ),
        Preset {
            hpf_enabled: true,
            hpf_freq_hz: Some(75.0),
            ..builtin_preset(
                "Laptop Speaker Enhancer",
                PresetCategory::Music,
                "Protects small speakers with a 75 Hz HPF while boosting upper bass and clarity.",
                -4.5,
                [0.0, 2.5, 4.5, 3.0, -1.5, 0.5, 1.5, 1.5, 2.0, 3.0],
            )
        },
    ]
}

#[derive(Debug, Clone)]
pub struct PresetManager {
    storage_dir: PathBuf,
    builtins: Vec<Preset>,
    user_presets: Vec<Preset>,
}

impl PresetManager {
    #[must_use]
    pub fn default_dir() -> PathBuf {
        if let Some(proj) = ProjectDirs::from("io", "AuraEQ", "AuraEQ") {
            proj.config_dir().join("presets")
        } else {
            PathBuf::from("presets")
        }
    }

    #[must_use]
    pub fn new(storage_dir: PathBuf) -> Self {
        Self {
            storage_dir,
            builtins: builtin_presets(),
            user_presets: Vec::new(),
        }
    }

    #[must_use]
    pub fn storage_dir(&self) -> &Path {
        &self.storage_dir
    }

    pub fn load_user_presets(&mut self) -> Result<usize, PresetError> {
        self.user_presets.clear();
        if !self.storage_dir.exists() {
            return Ok(0);
        }

        for entry in fs::read_dir(&self.storage_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let raw = match fs::read_to_string(&path) {
                Ok(content) => content,
                Err(_) => continue,
            };
            let parsed: Result<Preset, _> = match ext.as_str() {
                "json" => serde_json::from_str(&raw).map_err(PresetError::from),
                "toml" => toml::from_str(&raw).map_err(PresetError::from),
                _ => continue,
            };
            if let Ok(mut preset) = parsed {
                preset = preset.sanitized();
                preset.builtin = false;
                if !preset.name.is_empty() && !self.is_builtin_name(&preset.name) {
                    self.upsert_user_preset_in_memory(preset);
                }
            }
        }

        self.user_presets.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        Ok(self.user_presets.len())
    }

    #[must_use]
    pub fn all_presets(&self) -> Vec<Preset> {
        let mut list = self.builtins.clone();
        list.extend(self.user_presets.iter().cloned());
        list
    }

    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Preset> {
        self.builtins
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                self.user_presets
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
            })
    }

    pub fn save_user_preset(&mut self, mut preset: Preset) -> Result<PathBuf, PresetError> {
        preset = preset.sanitized();
        if preset.name.is_empty() {
            return Err(PresetError::EmptyName);
        }
        if self.is_builtin_name(&preset.name) {
            return Err(PresetError::ProtectedBuiltin(preset.name));
        }
        preset.builtin = false;

        fs::create_dir_all(&self.storage_dir)?;
        let file_path = self.user_preset_path(&preset.name);
        let serialized = serde_json::to_string_pretty(&preset)?;
        fs::write(&file_path, serialized)?;

        self.upsert_user_preset_in_memory(preset);
        self.user_presets.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        Ok(file_path)
    }

    pub fn delete_user_preset(&mut self, name: &str) -> Result<(), PresetError> {
        if self.is_builtin_name(name) {
            return Err(PresetError::ProtectedBuiltin(name.to_string()));
        }

        let pos = self
            .user_presets
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| PresetError::NotFound(name.to_string()))?;

        let removed = self.user_presets.remove(pos);
        let json_path = self.user_preset_path(&removed.name);
        if json_path.exists() {
            fs::remove_file(json_path)?;
        }
        let toml_path = self
            .storage_dir
            .join(format!("{}.toml", sanitize_filename(&removed.name)));
        if toml_path.exists() {
            fs::remove_file(toml_path)?;
        }
        Ok(())
    }

    pub fn export_json(&self, name: &str) -> Result<String, PresetError> {
        let preset = self
            .find(name)
            .ok_or_else(|| PresetError::NotFound(name.to_string()))?;
        Ok(serde_json::to_string_pretty(preset)?)
    }

    pub fn import_json(&mut self, json: &str) -> Result<Preset, PresetError> {
        let mut preset: Preset = serde_json::from_str(json)?;
        preset = preset.sanitized();
        preset.builtin = false;
        self.save_user_preset(preset.clone())?;
        Ok(preset)
    }

    pub fn export_toml(&self, name: &str) -> Result<String, PresetError> {
        let preset = self
            .find(name)
            .ok_or_else(|| PresetError::NotFound(name.to_string()))?;
        Ok(toml::to_string_pretty(preset)?)
    }

    pub fn import_toml(&mut self, toml_str: &str) -> Result<Preset, PresetError> {
        let mut preset: Preset = toml::from_str(toml_str)?;
        preset = preset.sanitized();
        preset.builtin = false;
        self.save_user_preset(preset.clone())?;
        Ok(preset)
    }

    pub fn import_autoeq_txt(&mut self, name: &str, text: &str) -> Result<Preset, PresetError> {
        let preset = parse_autoeq_txt(name, text)?;
        self.save_user_preset(preset.clone())?;
        Ok(preset)
    }

    pub fn export_autoeq_txt(&self, name: &str) -> Result<String, PresetError> {
        let preset = self
            .find(name)
            .ok_or_else(|| PresetError::NotFound(name.to_string()))?;
        Ok(export_autoeq_txt(preset))
    }

    /// Auto-detects JSON, TOML, or AutoEQ/Equalizer APO `.txt` preset text and imports it.
    pub fn import_auto_format(
        &mut self,
        fallback_name: &str,
        text: &str,
    ) -> Result<Preset, PresetError> {
        let trimmed = text.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('{') {
            self.import_json(trimmed)
        } else if trimmed.lines().any(|line| {
            let t = line.trim_start();
            t.starts_with("gains_db") && t.contains('=')
        }) {
            self.import_toml(trimmed)
        } else {
            self.import_autoeq_txt(fallback_name, trimmed)
        }
    }

    /// Searches all built-in and user presets by case-insensitive substring on name or description,
    /// optionally filtered by category.
    #[must_use]
    pub fn search_presets(&self, query: &str, category: Option<PresetCategory>) -> Vec<Preset> {
        let needle = query.trim().to_ascii_lowercase();
        self.all_presets()
            .into_iter()
            .filter(|preset| {
                let category_ok = category.is_none_or(|cat| preset.category == cat);
                let query_ok = needle.is_empty()
                    || preset.name.to_ascii_lowercase().contains(&needle)
                    || preset.description.to_ascii_lowercase().contains(&needle);
                category_ok && query_ok
            })
            .collect()
    }

    fn is_builtin_name(&self, name: &str) -> bool {
        self.builtins
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(name))
    }

    fn upsert_user_preset_in_memory(&mut self, preset: Preset) {
        if let Some(existing) = self
            .user_presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&preset.name))
        {
            *existing = preset;
        } else {
            self.user_presets.push(preset);
        }
    }

    fn user_preset_path(&self, name: &str) -> PathBuf {
        self.storage_dir
            .join(format!("{}.json", sanitize_filename(name)))
    }
}

fn sanitize_filename(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch.to_ascii_lowercase());
        } else if ch.is_whitespace() {
            slug.push('_');
        }
    }
    if slug.is_empty() {
        "custom_preset".to_string()
    } else {
        slug
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn contains_fifteen_builtin_presets() {
        let builtins = builtin_presets();
        assert_eq!(builtins.len(), 15);
        let expected = [
            "Flat",
            "Bass Boost",
            "Super Bass",
            "Warm Bass (Speakers)",
            "Vocal Clarity",
            "Rock",
            "Electronic",
            "Jazz",
            "Classical",
            "Acoustic",
            "Gaming",
            "Late Night",
            "Broadcast / Podcast HPF",
            "Studio Shelf Tilt",
            "Laptop Speaker Enhancer",
        ];
        for name in expected {
            assert!(
                builtins.iter().any(|p| p.name == name && p.builtin),
                "missing builtin preset {name}"
            );
        }

        let bass_boost = builtins
            .iter()
            .find(|p| p.name == "Bass Boost")
            .expect("Bass Boost builtin must exist");
        assert_eq!(bass_boost.preamp_db, -6.0);
        assert_eq!(
            bass_boost.gains_db,
            [6.5, 7.5, 6.0, 3.0, -1.5, -2.0, -1.0, 0.5, 1.5, 2.0]
        );

        let super_bass = builtins
            .iter()
            .find(|p| p.name == "Super Bass")
            .expect("Super Bass builtin must exist");
        assert_eq!(super_bass.category, PresetCategory::Music);
        assert_eq!(super_bass.preamp_db, -9.5);
        assert_eq!(
            super_bass.gains_db,
            [10.0, 11.5, 10.5, 6.5, -3.0, -4.0, -3.0, -0.5, 1.5, 2.5]
        );

        let warm_bass = builtins
            .iter()
            .find(|p| p.name == "Warm Bass (Speakers)")
            .expect("Warm Bass (Speakers) builtin must exist");
        assert_eq!(warm_bass.category, PresetCategory::Music);
        assert_eq!(warm_bass.preamp_db, -7.5);
        assert_eq!(
            warm_bass.gains_db,
            [4.0, 8.5, 10.0, 7.5, -2.5, -3.0, -2.0, 0.5, 2.0, 2.5]
        );

        let broadcast = builtins
            .iter()
            .find(|p| p.name == "Broadcast / Podcast HPF")
            .expect("Broadcast / Podcast HPF builtin must exist");
        assert_eq!(broadcast.category, PresetCategory::Voice);
        assert!(broadcast.hpf_enabled);
        assert_eq!(broadcast.hpf_freq_hz, Some(90.0));
        let broadcast_params = broadcast.to_eq_parameters(true, true);
        assert!(broadcast_params.hpf_enabled);
        assert_eq!(broadcast_params.hpf_freq_hz, 90.0);

        let laptop = builtins
            .iter()
            .find(|p| p.name == "Laptop Speaker Enhancer")
            .expect("Laptop Speaker Enhancer builtin must exist");
        assert!(laptop.hpf_enabled);
        assert_eq!(laptop.hpf_freq_hz, Some(75.0));
    }

    #[test]
    fn save_reload_and_delete_user_preset() {
        let tmp = TempDir::new().expect("tempdir");
        let mut manager = PresetManager::new(tmp.path().to_path_buf());

        let mut params = EqParameters::flat();
        params.set_preamp(-2.5);
        params.set_band_gain(0, 4.0);
        params.set_band_gain(8, 3.0);
        params.set_band_freq(5, 1250.0);
        params.set_band_q(5, 2.5);
        params.set_band_filter_kind(4, FilterKind::Notch);
        params.set_band_enabled(3, false);
        params.set_hpf(true, 85.0);
        params.set_lpf(true, 16_500.0);
        let custom = Preset::from_eq_parameters(
            "My Studio Headphones",
            PresetCategory::Custom,
            "Custom tuning",
            &params,
        );

        let saved_path = manager
            .save_user_preset(custom.clone())
            .expect("save user preset");
        assert!(saved_path.exists());
        assert_eq!(manager.all_presets().len(), 16);

        // Reload in a fresh manager instance
        let mut reloaded = PresetManager::new(tmp.path().to_path_buf());
        let count = reloaded.load_user_presets().expect("load user presets");
        assert_eq!(count, 1);
        let found = reloaded
            .find("My Studio Headphones")
            .expect("reloaded preset should exist");
        assert_eq!(found.gains_db, custom.gains_db);
        assert_eq!(found.preamp_db, custom.preamp_db);
        assert_eq!(found.freqs_hz, custom.freqs_hz);
        assert_eq!(found.q_factors, custom.q_factors);
        assert_eq!(found.filter_kinds, custom.filter_kinds);
        assert_eq!(found.band_enabled, custom.band_enabled);
        assert_eq!(found.hpf_enabled, custom.hpf_enabled);
        assert_eq!(found.hpf_freq_hz, custom.hpf_freq_hz);
        assert_eq!(found.lpf_enabled, custom.lpf_enabled);
        assert_eq!(found.lpf_freq_hz, custom.lpf_freq_hz);
        assert!(!found.builtin);
        assert_eq!(found.to_eq_parameters(true, true), params.sanitized());

        reloaded
            .delete_user_preset("My Studio Headphones")
            .expect("delete custom preset");
        assert!(reloaded.find("My Studio Headphones").is_none());
        assert!(!saved_path.exists());
    }

    #[test]
    fn builtin_presets_are_protected_from_delete_and_overwrite() {
        let tmp = TempDir::new().expect("tempdir");
        let mut manager = PresetManager::new(tmp.path().to_path_buf());

        for protected_name in ["Flat", "Super Bass", "Warm Bass (Speakers)"] {
            let del_err = manager
                .delete_user_preset(protected_name)
                .expect_err("deleting builtin should fail");
            assert!(matches!(del_err, PresetError::ProtectedBuiltin(_)));
        }

        for protected_name in ["Rock", "Super Bass", "Warm Bass (Speakers)"] {
            let overwrite = Preset {
                name: protected_name.to_string(),
                category: PresetCategory::Custom,
                description: "attempted overwrite".to_string(),
                preamp_db: 0.0,
                gains_db: [1.0; BAND_COUNT],
                freqs_hz: None,
                q_factors: None,
                filter_kinds: None,
                band_enabled: None,
                hpf_enabled: false,
                hpf_freq_hz: None,
                lpf_enabled: false,
                lpf_freq_hz: None,
                balance: 0.0,
                tone_bass_db: None,
                tone_treble_db: None,
                tone_tilt_db: None,
                builtin: false,
            };
            let save_err = manager
                .save_user_preset(overwrite)
                .expect_err("overwriting builtin should fail");
            assert!(matches!(save_err, PresetError::ProtectedBuiltin(_)));
        }
    }

    #[test]
    fn json_and_toml_roundtrip() {
        let tmp = TempDir::new().expect("tempdir");
        let mut manager = PresetManager::new(tmp.path().to_path_buf());

        let original = Preset {
            name: "Warm Desk".to_string(),
            category: PresetCategory::Custom,
            description: "Desktop nearfield monitors".to_string(),
            preamp_db: -1.5,
            gains_db: [2.0, 1.5, 0.5, 0.0, -0.5, 0.0, 1.0, 1.5, 2.0, 1.0],
            freqs_hz: Some(BAND_FREQUENCIES),
            q_factors: Some(DEFAULT_BAND_Q_FACTORS),
            filter_kinds: Some(DEFAULT_BAND_FILTER_KINDS),
            band_enabled: Some(DEFAULT_BAND_ENABLED),
            hpf_enabled: true,
            hpf_freq_hz: Some(80.0),
            lpf_enabled: false,
            lpf_freq_hz: Some(18_000.0),
            balance: -0.25,
            tone_bass_db: Some(2.5),
            tone_treble_db: Some(-1.0),
            tone_tilt_db: Some(1.5),
            builtin: false,
        };
        manager
            .save_user_preset(original.clone())
            .expect("save original");

        let json = manager.export_json("Warm Desk").expect("export json");
        let toml_str = manager.export_toml("Warm Desk").expect("export toml");

        let mut other_tmp_mgr = PresetManager::new(TempDir::new().unwrap().path().to_path_buf());
        let from_json = other_tmp_mgr.import_json(&json).expect("import json");
        assert_eq!(from_json.name, original.name);
        assert_eq!(from_json.gains_db, original.gains_db);
        assert_eq!(from_json.hpf_enabled, original.hpf_enabled);
        assert_eq!(from_json.hpf_freq_hz, original.hpf_freq_hz);
        assert_eq!(from_json.tone_bass_db, original.tone_bass_db);
        assert_eq!(from_json.tone_treble_db, original.tone_treble_db);
        assert_eq!(from_json.tone_tilt_db, original.tone_tilt_db);

        let mut toml_tmp_mgr = PresetManager::new(TempDir::new().unwrap().path().to_path_buf());
        let from_toml = toml_tmp_mgr.import_toml(&toml_str).expect("import toml");
        assert_eq!(from_toml.name, original.name);
        assert_eq!(from_toml.preamp_db, original.preamp_db);
        assert_eq!(from_toml.gains_db, original.gains_db);
        assert_eq!(from_toml.hpf_enabled, original.hpf_enabled);
        assert_eq!(from_toml.hpf_freq_hz, original.hpf_freq_hz);
        assert_eq!(from_toml.tone_bass_db, original.tone_bass_db);
        assert_eq!(from_toml.tone_treble_db, original.tone_treble_db);
        assert_eq!(from_toml.tone_tilt_db, original.tone_tilt_db);

        let autoeq_export = export_autoeq_txt(&original);
        assert!(autoeq_export.contains("Filter 12: ON LS Fc 105 Hz Gain 2.50 dB Q 0.707\n"));
        assert!(autoeq_export.contains("Filter 13: ON HS Fc 6000 Hz Gain -1.00 dB Q 0.707\n"));
        assert!(autoeq_export.contains("Filter 14: ON LS Fc 1000 Hz Gain -1.50 dB Q 0.500\n"));
        assert!(autoeq_export.contains("Filter 15: ON HS Fc 1000 Hz Gain 1.50 dB Q 0.500\n"));
    }

    #[test]
    fn legacy_preset_json_without_parametric_fields_deserializes_cleanly() {
        let legacy_json = r#"{
            "name": "Legacy Club",
            "category": "Music",
            "description": "Old preset schema",
            "preamp_db": -3.0,
            "gains_db": [4.0, 3.0, 1.0, 0.0, -1.0, 0.0, 1.0, 2.0, 3.0, 2.0],
            "builtin": false
        }"#;

        let parsed: Preset =
            serde_json::from_str(legacy_json).expect("legacy preset JSON should deserialize");
        assert_eq!(parsed.name, "Legacy Club");
        assert!(parsed.freqs_hz.is_none());
        assert!(parsed.q_factors.is_none());
        assert!(parsed.filter_kinds.is_none());
        assert!(parsed.band_enabled.is_none());
        assert!(!parsed.hpf_enabled);
        assert!(parsed.hpf_freq_hz.is_none());
        assert!(!parsed.lpf_enabled);
        assert!(parsed.lpf_freq_hz.is_none());

        let params = parsed.to_eq_parameters(true, true);
        assert_eq!(params.freqs_hz, BAND_FREQUENCIES);
        assert_eq!(params.q_factors, DEFAULT_BAND_Q_FACTORS);
        assert_eq!(params.filter_kinds, DEFAULT_BAND_FILTER_KINDS);
        assert_eq!(params.band_enabled, DEFAULT_BAND_ENABLED);
        assert!(!params.hpf_enabled);
        assert_eq!(params.hpf_freq_hz, DEFAULT_HPF_FREQ_HZ);
        assert!(!params.lpf_enabled);
        assert_eq!(params.lpf_freq_hz, DEFAULT_LPF_FREQ_HZ);
        assert_eq!(params.balance, 0.0);
        assert_eq!(params.tone_bass_db, 0.0);
        assert_eq!(params.tone_treble_db, 0.0);
        assert_eq!(params.tone_tilt_db, 0.0);
    }

    #[test]
    fn autoeq_parametric_parse_and_export_roundtrip() {
        let sample = "\
# AutoEQ Sennheiser HD 650 (oratory1990)
// Inline comment style
Preamp: -6.2 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.71
Filter 2: ON PK Fc 220 Hz Gain -1.8 dB Q 1.40
Filter 3: OFF PK Fc 1000 Hz Gain 2.0 dB Q 2.00
Filter 4: ON HSC Fc 10000 Hz Gain 3.2 dB Q 0.70
Filter 5: ON NO Fc 5500 Hz Q 6.00
";
        let parsed = parse_autoeq_txt("HD 650 Harman", sample).expect("parse AutoEQ parametric");
        assert_eq!(parsed.name, "HD 650 Harman");
        assert_eq!(parsed.category, PresetCategory::Custom);
        assert!(!parsed.builtin);
        assert!((parsed.preamp_db - (-6.2)).abs() < 1e-4);

        let freqs = parsed.freqs_hz.expect("freqs");
        let qs = parsed.q_factors.expect("qs");
        let kinds = parsed.filter_kinds.expect("kinds");
        let enabled = parsed.band_enabled.expect("enabled");

        assert_eq!(kinds[0], FilterKind::LowShelf);
        assert!((freqs[0] - 105.0).abs() < 1e-3);
        assert!((parsed.gains_db[0] - 5.5).abs() < 1e-3);
        assert!((qs[0] - 0.71).abs() < 1e-3);
        assert!(enabled[0]);

        assert_eq!(kinds[1], FilterKind::Peaking);
        assert!((freqs[1] - 220.0).abs() < 1e-3);
        assert!((parsed.gains_db[1] - (-1.8)).abs() < 1e-3);

        assert!(!enabled[2]);
        assert_eq!(kinds[3], FilterKind::HighShelf);
        assert_eq!(kinds[4], FilterKind::Notch);
        assert_eq!(parsed.gains_db[4], 0.0);

        // Unused trailing bands 5..10 must be disabled and 0 dB
        for (idx, (&is_enabled, &gain)) in enabled
            .iter()
            .zip(parsed.gains_db.iter())
            .enumerate()
            .skip(5)
        {
            assert!(!is_enabled, "unused band {idx} should be disabled");
            assert_eq!(gain, 0.0);
        }

        let exported = export_autoeq_txt(&parsed);
        assert!(exported.contains("# AuraEQ Preset: HD 650 Harman\n"));
        assert!(exported.contains("Preamp: -6.20 dB\n"));
        assert!(exported.contains("Filter 1: ON LS Fc 105 Hz Gain 5.50 dB Q 0.710\n"));
        assert!(exported.contains("Filter 3: OFF PK Fc 1000 Hz Gain 2.00 dB Q 2.000\n"));
        assert!(exported.contains("Filter 5: ON NO Fc 5500 Hz Q 6.000\n"));

        let reparsed = parse_autoeq_txt("HD 650 Roundtrip", &exported).expect("reparse exported");
        assert!((reparsed.preamp_db - parsed.preamp_db).abs() < 1e-3);
        assert_eq!(reparsed.filter_kinds, parsed.filter_kinds);
        assert_eq!(reparsed.band_enabled, parsed.band_enabled);
        for i in 0..BAND_COUNT {
            assert!((reparsed.gains_db[i] - parsed.gains_db[i]).abs() < 0.02);
        }
    }

    #[test]
    fn autoeq_overflow_hpf_lpf_and_graphiceq_interpolation_work() {
        // 10 bands + Filter 11 HPQ + Filter 12 LPQ
        let mut text = String::from("Preamp: -3.0 dB\n");
        for (i, &freq) in BAND_FREQUENCIES.iter().enumerate() {
            text.push_str(&format!(
                "Filter {}: ON PK Fc {freq} Hz Gain 1.0 dB Q 1.414\n",
                i + 1,
            ));
        }
        text.push_str("Filter 11: ON HPQ Fc 85 Hz Q 0.707\n");
        text.push_str("Filter 12: ON LPQ Fc 16000 Hz Q 0.707\n");

        let parsed = parse_autoeq_txt("With Shelf Cuts", &text).expect("parse 12 filters");
        assert!(parsed.hpf_enabled);
        assert_eq!(parsed.hpf_freq_hz, Some(85.0));
        assert!(parsed.lpf_enabled);
        assert_eq!(parsed.lpf_freq_hz, Some(16_000.0));

        let exported = export_autoeq_txt(&parsed);
        assert!(exported.contains("Filter 11: ON HPQ Fc 85 Hz Q 0.707\n"));
        assert!(exported.contains("Filter 12: ON LPQ Fc 16000 Hz Q 0.707\n"));

        // GraphicEQ log-frequency interpolation test
        let graphic = "Preamp: -2.0 dB\nGraphicEQ: 20 6.0; 1000 0.0; 20000 -4.0\n";
        let geq = parse_autoeq_txt("GraphicEQ Import", graphic).expect("parse GraphicEQ");
        assert!((geq.preamp_db - (-2.0)).abs() < 1e-4);
        assert!(
            (geq.gains_db[5] - 0.0).abs() < 1e-3,
            "1000 Hz should be 0 dB"
        );
        assert!(geq.gains_db[0] > 3.0 && geq.gains_db[0] < 6.0);
        assert!(geq.gains_db[9] < 0.0 && geq.gains_db[9] > -4.0);

        // Invalid / empty AutoEQ text fails with AutoEqParse
        assert!(matches!(
            parse_autoeq_txt("Bad", "   # only comment\n"),
            Err(PresetError::AutoEqParse(_))
        ));
    }

    #[test]
    fn preset_manager_auto_format_import_and_search() {
        let tmp = TempDir::new().expect("tempdir");
        let mut manager = PresetManager::new(tmp.path().to_path_buf());

        // Import AutoEQ text via import_auto_format
        let autoeq_text = "Preamp: -4.0 dB\nFilter 1: ON PK Fc 100 Hz Gain 4.0 dB Q 1.0\n";
        let imported_txt = manager
            .import_auto_format("AutoEQ Test", autoeq_text)
            .expect("import auto format autoeq");
        assert_eq!(imported_txt.name, "AutoEQ Test");
        assert!(
            manager
                .export_autoeq_txt("AutoEQ Test")
                .expect("export autoeq")
                .contains("Preamp: -4.00 dB")
        );

        // Import JSON via import_auto_format
        let mut json_preset = imported_txt.clone();
        json_preset.name = "JSON Auto Import".to_string();
        let json_str = serde_json::to_string(&json_preset).expect("serialize json");
        let imported_json = manager
            .import_auto_format("Ignored Fallback", &json_str)
            .expect("import auto format json");
        assert_eq!(imported_json.name, "JSON Auto Import");

        // Import TOML via import_auto_format
        let mut toml_preset = imported_txt;
        toml_preset.name = "TOML Auto Import".to_string();
        let toml_str = toml::to_string(&toml_preset).expect("serialize toml");
        let imported_toml = manager
            .import_auto_format("Ignored Fallback", &toml_str)
            .expect("import auto format toml");
        assert_eq!(imported_toml.name, "TOML Auto Import");

        // Search presets by query and category
        assert_eq!(PresetCategory::ALL.len(), 5);
        let bass_results = manager.search_presets("bass", None);
        assert!(bass_results.len() >= 3);
        let voice_results = manager.search_presets("", Some(PresetCategory::Voice));
        assert!(
            voice_results
                .iter()
                .all(|p| p.category == PresetCategory::Voice)
        );
        assert!(!voice_results.is_empty());
        let custom_filtered = manager.search_presets("toml", Some(PresetCategory::Custom));
        assert_eq!(custom_filtered.len(), 1);
        assert_eq!(custom_filtered[0].name, "TOML Auto Import");
    }
}
