use aura_dsp::EqParameters;
use serde::{Deserialize, Serialize};

use crate::backup::ConfigBackup;
use crate::device::AudioDevice;
use crate::error::AudioError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendStatus {
    pub backend_name: String,
    pub available: bool,
    pub applied: bool,
    pub bypassed: bool,
    pub active_device_id: Option<String>,
    pub last_backup_id: Option<String>,
    pub detail: String,
}

impl BackendStatus {
    #[must_use]
    pub fn unavailable(backend_name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            backend_name: backend_name.into(),
            available: false,
            applied: false,
            bypassed: false,
            active_device_id: None,
            last_backup_id: None,
            detail: detail.into(),
        }
    }
}

pub trait AudioBackend: Send + Sync {
    fn name(&self) -> &str;

    fn is_available(&self) -> bool;

    fn list_devices(&self) -> Result<Vec<AudioDevice>, AudioError>;

    fn default_device(&self) -> Result<Option<AudioDevice>, AudioError>;

    fn status(&self) -> BackendStatus;

    fn preview_config(
        &self,
        params: &EqParameters,
        target_device_id: Option<&str>,
    ) -> Result<String, AudioError>;

    fn backup_system_config(&mut self) -> Result<ConfigBackup, AudioError>;

    fn apply_eq(
        &mut self,
        params: &EqParameters,
        target_device_id: Option<&str>,
    ) -> Result<ConfigBackup, AudioError>;

    fn restore_system_config(&mut self, backup: &ConfigBackup) -> Result<(), AudioError>;

    fn bypass(&mut self, bypassed: bool) -> Result<(), AudioError>;

    /// Lists persisted system audio configuration backups sorted newest-first.
    fn list_backups(&self) -> Result<Vec<ConfigBackup>, AudioError> {
        Ok(Vec::new())
    }

    /// Pushes real-time parameter updates (sliders, preamp, bypass) to an already-active
    /// audio processing pipeline without restarting or rewriting backups.
    /// Returns `Ok(true)` if updated live, `Ok(false)` if live update is not active/supported.
    fn update_live_params(&mut self, _params: &EqParameters) -> Result<bool, AudioError> {
        Ok(false)
    }
}
