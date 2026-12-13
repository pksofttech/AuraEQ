use std::path::PathBuf;

use chrono::Utc;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackedUpFile {
    pub original_path: PathBuf,
    pub backup_path: PathBuf,
    pub existed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigBackup {
    pub id: String,
    pub created_at: String,
    pub backend: String,
    pub files: Vec<BackedUpFile>,
    pub notes: String,
    #[serde(default)]
    pub original_default_sink: Option<String>,
    #[serde(default)]
    pub original_sink_volume_percent: Option<u16>,
}

impl ConfigBackup {
    #[must_use]
    pub fn new(
        backend: impl Into<String>,
        files: Vec<BackedUpFile>,
        notes: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        let backend_str = backend.into();
        let id = format!(
            "{}-{}",
            backend_str.to_lowercase().replace(' ', "_"),
            now.format("%Y%m%dT%H%M%S%.3fZ")
        );
        Self {
            id,
            created_at: now.to_rfc3339(),
            backend: backend_str,
            files,
            notes: notes.into(),
            original_default_sink: None,
            original_sink_volume_percent: None,
        }
    }

    #[must_use]
    pub fn with_original_default_sink(mut self, sink: Option<String>) -> Self {
        self.original_default_sink = sink;
        self
    }

    #[must_use]
    pub fn with_original_sink_volume_percent(mut self, volume_percent: Option<u16>) -> Self {
        self.original_sink_volume_percent = volume_percent;
        self
    }
}
