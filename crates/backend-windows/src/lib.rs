//! Windows Equalizer APO audio backend for AuraEQ.

pub mod config;
pub mod discovery;

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use aura_audio_core::{
    AudioBackend, AudioDevice, AudioError, BackedUpFile, BackendStatus, ConfigBackup, SafetyGuard,
};
use aura_dsp::EqParameters;
use directories::ProjectDirs;
use tracing::{debug, info, warn};

pub use config::{
    APO_MAIN_CONFIG, AURAEQ_APO_FILENAME, AURAEQ_INCLUDE_COMMENT, INCLUDE_DIRECTIVE,
    ensure_include_directive, generate_equalizer_apo_config, generate_graphic_eq_line,
    remove_include_directive,
};
pub use discovery::{discover_windows_devices, parse_windows_audio_devices_json};

pub const DEFAULT_APO_CONFIG_DIR: &str = r"C:\Program Files\EqualizerAPO\config";
const BACKUP_MANIFEST_FILENAME: &str = "manifest.json";

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn default_backup_dir() -> PathBuf {
    ProjectDirs::from("io", "auraeq", "AuraEQ")
        .map(|dirs| dirs.data_local_dir().join("backups").join("equalizer_apo"))
        .unwrap_or_else(|| PathBuf::from("backups").join("equalizer_apo"))
}

fn map_io_error(err: io::Error, context: &str) -> AudioError {
    if err.kind() == io::ErrorKind::PermissionDenied {
        AudioError::PermissionDenied(format!("{context}: {err}"))
    } else {
        AudioError::Io(err)
    }
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), AudioError> {
    let parent = path.parent().ok_or_else(|| {
        AudioError::ConfigError(format!(
            "cannot determine parent directory for {}",
            path.display()
        ))
    })?;

    fs::create_dir_all(parent).map_err(|err| {
        map_io_error(
            err,
            &format!("failed to create directory {}", parent.display()),
        )
    })?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("auraeq");
    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));

    let write_res = (|| -> io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(map_io_error(
            err,
            &format!("failed to write temporary file {}", tmp_path.display()),
        ));
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(map_io_error(
            err,
            &format!(
                "failed to atomically replace {} with {}",
                path.display(),
                tmp_path.display()
            ),
        ));
    }

    Ok(())
}

/// System-wide Equalizer APO backend for Windows.
#[derive(Debug, Clone)]
pub struct EqualizerApoBackend {
    apo_config_dir: PathBuf,
    backup_dir: PathBuf,
    applied: bool,
    bypassed: bool,
    active_device_id: Option<String>,
    last_params: Option<EqParameters>,
    last_backup: Option<ConfigBackup>,
}

impl Default for EqualizerApoBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl EqualizerApoBackend {
    /// Creates a new backend using the standard Windows Equalizer APO config directory
    /// and AuraEQ's local data backup directory. Does not touch the filesystem.
    #[must_use]
    pub fn new() -> Self {
        Self::with_paths(PathBuf::from(DEFAULT_APO_CONFIG_DIR), default_backup_dir())
    }

    /// Creates a backend with explicit Equalizer APO config and backup directories.
    /// Does not touch the filesystem.
    #[must_use]
    pub fn with_paths(apo_config_dir: PathBuf, backup_dir: PathBuf) -> Self {
        Self {
            apo_config_dir,
            backup_dir,
            applied: false,
            bypassed: false,
            active_device_id: None,
            last_params: None,
            last_backup: None,
        }
    }

    #[must_use]
    pub fn apo_config_dir(&self) -> &Path {
        &self.apo_config_dir
    }

    #[must_use]
    pub fn backup_dir(&self) -> &Path {
        &self.backup_dir
    }

    #[must_use]
    pub fn last_backup(&self) -> Option<&ConfigBackup> {
        self.last_backup.as_ref()
    }

    /// Scans `backup_dir` for valid backup manifests and returns them sorted newest-first.
    pub fn list_persisted_backups(&self) -> Result<Vec<ConfigBackup>, AudioError> {
        if !self.backup_dir.exists() {
            return Ok(Vec::new());
        }

        let entries = fs::read_dir(&self.backup_dir).map_err(|err| {
            map_io_error(
                err,
                &format!(
                    "failed to read backup directory {}",
                    self.backup_dir.display()
                ),
            )
        })?;

        let mut backups = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| {
                AudioError::BackupError(format!("failed to read backup directory entry: {err}"))
            })?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let manifest_path = path.join(BACKUP_MANIFEST_FILENAME);
            if !manifest_path.is_file() {
                continue;
            }
            match fs::read_to_string(&manifest_path) {
                Ok(raw) => match serde_json::from_str::<ConfigBackup>(&raw) {
                    Ok(backup) => backups.push(backup),
                    Err(err) => {
                        warn!(
                            path = %manifest_path.display(),
                            error = %err,
                            "skipping unreadable Equalizer APO backup manifest"
                        );
                    }
                },
                Err(err) => {
                    warn!(
                        path = %manifest_path.display(),
                        error = %err,
                        "failed to read Equalizer APO backup manifest"
                    );
                }
            }
        }

        backups.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });

        Ok(backups)
    }

    /// Scans `backup_dir` for backup manifests and returns the most recent valid [`ConfigBackup`].
    pub fn load_latest_backup(&self) -> Result<Option<ConfigBackup>, AudioError> {
        Ok(self.list_persisted_backups()?.into_iter().next())
    }

    fn main_config_path(&self) -> PathBuf {
        self.apo_config_dir.join(APO_MAIN_CONFIG)
    }

    fn auraeq_config_path(&self) -> PathBuf {
        self.apo_config_dir.join(AURAEQ_APO_FILENAME)
    }

    fn allocate_snapshot_dir(&self, backup: &mut ConfigBackup) -> Result<PathBuf, AudioError> {
        fs::create_dir_all(&self.backup_dir).map_err(|err| {
            if err.kind() == io::ErrorKind::PermissionDenied {
                AudioError::PermissionDenied(format!(
                    "failed to create backup directory {}: {err}",
                    self.backup_dir.display()
                ))
            } else {
                AudioError::BackupError(format!(
                    "failed to create backup directory {}: {err}",
                    self.backup_dir.display()
                ))
            }
        })?;

        let base_id = backup.id.clone();
        let mut suffix: u32 = 0;
        loop {
            let candidate_id = if suffix == 0 {
                base_id.clone()
            } else {
                format!("{base_id}-{suffix}")
            };
            let candidate_dir = self.backup_dir.join(&candidate_id);
            match fs::create_dir(&candidate_dir) {
                Ok(()) => {
                    backup.id = candidate_id;
                    return Ok(candidate_dir);
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    suffix = suffix.saturating_add(1);
                }
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                    return Err(AudioError::PermissionDenied(format!(
                        "failed to create snapshot directory {}: {err}",
                        candidate_dir.display()
                    )));
                }
                Err(err) => {
                    return Err(AudioError::BackupError(format!(
                        "failed to create snapshot directory {}: {err}",
                        candidate_dir.display()
                    )));
                }
            }
        }
    }
}

impl AudioBackend for EqualizerApoBackend {
    fn name(&self) -> &str {
        "Equalizer APO"
    }

    fn is_available(&self) -> bool {
        cfg!(target_os = "windows") && self.apo_config_dir.exists()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, AudioError> {
        discover_windows_devices()
    }

    fn default_device(&self) -> Result<Option<AudioDevice>, AudioError> {
        let devices = self.list_devices()?;
        if let Some(default_dev) = devices
            .iter()
            .find(|d| d.is_default && !d.is_aura_virtual_sink)
            .cloned()
        {
            return Ok(Some(default_dev));
        }
        Ok(devices.into_iter().find(|d| !d.is_aura_virtual_sink))
    }

    fn status(&self) -> BackendStatus {
        let available = self.is_available();
        let detail = if !available {
            if cfg!(target_os = "windows") {
                format!(
                    "Equalizer APO config directory not found at {}",
                    self.apo_config_dir.display()
                )
            } else {
                "Equalizer APO backend is only available on Windows".to_string()
            }
        } else if self.applied {
            if self.bypassed {
                "Equalizer APO active (bypassed — flat passthrough)".to_string()
            } else {
                "Equalizer APO active".to_string()
            }
        } else {
            format!("Equalizer APO ready at {}", self.apo_config_dir.display())
        };

        BackendStatus {
            backend_name: self.name().to_string(),
            available,
            applied: self.applied,
            bypassed: self.bypassed,
            active_device_id: self.active_device_id.clone(),
            last_backup_id: self.last_backup.as_ref().map(|b| b.id.clone()),
            detail,
        }
    }

    fn preview_config(
        &self,
        params: &EqParameters,
        target_device_id: Option<&str>,
    ) -> Result<String, AudioError> {
        generate_equalizer_apo_config(params, target_device_id)
    }

    fn backup_system_config(&mut self) -> Result<ConfigBackup, AudioError> {
        let mut backup = ConfigBackup::new(
            self.name(),
            Vec::new(),
            format!(
                "Snapshot of Equalizer APO config in {}",
                self.apo_config_dir.display()
            ),
        );
        let snapshot_dir = self.allocate_snapshot_dir(&mut backup)?;

        for filename in [APO_MAIN_CONFIG, AURAEQ_APO_FILENAME] {
            let original_path = self.apo_config_dir.join(filename);
            let backup_path = snapshot_dir.join(filename);
            let existed = original_path.exists();

            if existed {
                fs::copy(&original_path, &backup_path).map_err(|err| {
                    if err.kind() == io::ErrorKind::PermissionDenied {
                        AudioError::PermissionDenied(format!(
                            "failed to copy {} to backup {}: {err}",
                            original_path.display(),
                            backup_path.display()
                        ))
                    } else {
                        AudioError::BackupError(format!(
                            "failed to copy {} to backup {}: {err}",
                            original_path.display(),
                            backup_path.display()
                        ))
                    }
                })?;
            }

            backup.files.push(BackedUpFile {
                original_path,
                backup_path,
                existed,
            });
        }

        let manifest_path = snapshot_dir.join(BACKUP_MANIFEST_FILENAME);
        let manifest_json = serde_json::to_string_pretty(&backup).map_err(|err| {
            AudioError::BackupError(format!("failed to serialize backup manifest: {err}"))
        })?;
        write_atomic_bytes(&manifest_path, manifest_json.as_bytes()).map_err(|err| match err {
            AudioError::PermissionDenied(msg) => AudioError::PermissionDenied(msg),
            other => AudioError::BackupError(format!(
                "failed to write backup manifest {}: {other}",
                manifest_path.display()
            )),
        })?;

        info!(
            backup_id = %backup.id,
            snapshot_dir = %snapshot_dir.display(),
            "created Equalizer APO system config backup"
        );
        self.last_backup = Some(backup.clone());
        Ok(backup)
    }

    fn apply_eq(
        &mut self,
        params: &EqParameters,
        target_device_id: Option<&str>,
    ) -> Result<ConfigBackup, AudioError> {
        // Validate parameters and target device BEFORE creating backups or writing files.
        let sanitized = SafetyGuard::validate_params(params)?;
        if let Some(device_id) = target_device_id {
            SafetyGuard::validate_target_device(device_id)?;
        }
        let auraeq_content = generate_equalizer_apo_config(&sanitized, target_device_id)?;

        // Always create a verified backup prior to mutating Equalizer APO configuration.
        let backup = self.backup_system_config()?;

        fs::create_dir_all(&self.apo_config_dir).map_err(|err| {
            map_io_error(
                err,
                &format!(
                    "failed to ensure Equalizer APO config directory {}",
                    self.apo_config_dir.display()
                ),
            )
        })?;

        let auraeq_path = self.auraeq_config_path();
        write_atomic_bytes(&auraeq_path, auraeq_content.as_bytes())?;

        let main_path = self.main_config_path();
        let existing_main = match fs::read_to_string(&main_path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            Err(err) => {
                return Err(map_io_error(
                    err,
                    &format!("failed to read {}", main_path.display()),
                ));
            }
        };
        let updated_main = ensure_include_directive(&existing_main);
        write_atomic_bytes(&main_path, updated_main.as_bytes())?;

        self.applied = true;
        self.bypassed = !sanitized.enabled;
        self.active_device_id = target_device_id.map(|id| id.trim().to_string());
        self.last_params = Some(sanitized);

        info!(
            backup_id = %backup.id,
            auraeq_file = %auraeq_path.display(),
            main_config = %main_path.display(),
            bypassed = self.bypassed,
            "applied AuraEQ settings to Equalizer APO"
        );

        Ok(backup)
    }

    fn restore_system_config(&mut self, backup: &ConfigBackup) -> Result<(), AudioError> {
        // Pre-verify all backed-up files exist before mutating the system config directory.
        for file in &backup.files {
            if file.existed && !file.backup_path.is_file() {
                return Err(AudioError::RestoreError(format!(
                    "backup artifact missing at {}",
                    file.backup_path.display()
                )));
            }
        }

        for file in &backup.files {
            if file.existed {
                let bytes = fs::read(&file.backup_path).map_err(|err| {
                    AudioError::RestoreError(format!(
                        "failed to read backup artifact {}: {err}",
                        file.backup_path.display()
                    ))
                })?;
                write_atomic_bytes(&file.original_path, &bytes).map_err(|err| match err {
                    AudioError::PermissionDenied(msg) => AudioError::PermissionDenied(msg),
                    other => AudioError::RestoreError(format!(
                        "failed to restore {}: {other}",
                        file.original_path.display()
                    )),
                })?;
            } else if file.original_path.exists() {
                fs::remove_file(&file.original_path).map_err(|err| {
                    if err.kind() == io::ErrorKind::PermissionDenied {
                        AudioError::PermissionDenied(format!(
                            "failed to remove {}: {err}",
                            file.original_path.display()
                        ))
                    } else {
                        AudioError::RestoreError(format!(
                            "failed to remove {}: {err}",
                            file.original_path.display()
                        ))
                    }
                })?;
            }
        }

        self.applied = false;
        self.bypassed = false;
        self.active_device_id = None;

        info!(
            backup_id = %backup.id,
            "restored Equalizer APO system configuration from backup"
        );

        Ok(())
    }

    fn bypass(&mut self, bypassed: bool) -> Result<(), AudioError> {
        if self.applied {
            let mut params = self.last_params.clone().unwrap_or_else(EqParameters::flat);
            params.enabled = !bypassed;
            let content = generate_equalizer_apo_config(&params, self.active_device_id.as_deref())?;
            write_atomic_bytes(&self.auraeq_config_path(), content.as_bytes())?;
            self.last_params = Some(params);
            debug!(bypassed, "updated Equalizer APO auraeq.txt bypass state");
        }
        self.bypassed = bypassed;
        Ok(())
    }

    fn list_backups(&self) -> Result<Vec<ConfigBackup>, AudioError> {
        self.list_persisted_backups()
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn full_backup_apply_bypass_restore_lifecycle_preserves_user_config() {
        let apo_dir = TempDir::new().expect("create temp apo config dir");
        let backup_dir = TempDir::new().expect("create temp backup dir");

        let original_user_config =
            "# Existing Equalizer APO user config\nPreamp: -2.0 dB\nInclude: room_correction.txt\n";
        let main_config_path = apo_dir.path().join(APO_MAIN_CONFIG);
        let auraeq_path = apo_dir.path().join(AURAEQ_APO_FILENAME);
        fs::write(&main_config_path, original_user_config).expect("write initial user config.txt");

        let mut backend = EqualizerApoBackend::with_paths(
            apo_dir.path().to_path_buf(),
            backup_dir.path().to_path_buf(),
        );
        assert_eq!(backend.name(), "Equalizer APO");
        assert!(backend.last_backup().is_none());
        assert!(
            backend
                .load_latest_backup()
                .expect("load_latest_backup on empty dir")
                .is_none()
        );

        // Apply EQ with custom gains and a physical playback device.
        let mut params = EqParameters::flat();
        params.preamp_db = -4.0;
        params.gains_db[0] = 5.0;
        params.gains_db[4] = -2.0;
        params.gains_db[9] = 3.0;

        let backup = backend
            .apply_eq(&params, Some("Speakers (Realtek High Definition Audio)"))
            .expect("apply_eq should succeed");

        assert!(backend.status().applied);
        assert!(!backend.status().bypassed);
        assert_eq!(
            backend.status().active_device_id.as_deref(),
            Some("Speakers (Realtek High Definition Audio)")
        );
        assert_eq!(
            backend.last_backup().map(|b| b.id.as_str()),
            Some(backup.id.as_str())
        );

        // Verify backup manifest recorded config.txt existed and auraeq.txt did not.
        assert_eq!(backup.files.len(), 2);
        let main_entry = backup
            .files
            .iter()
            .find(|f| f.original_path == main_config_path)
            .expect("config.txt backup entry");
        assert!(main_entry.existed);
        assert!(main_entry.backup_path.is_file());

        let aura_entry = backup
            .files
            .iter()
            .find(|f| f.original_path == auraeq_path)
            .expect("auraeq.txt backup entry");
        assert!(!aura_entry.existed);
        assert!(!aura_entry.backup_path.exists());

        // Verify manifest.json can be reloaded by a fresh backend instance.
        let fresh_backend = EqualizerApoBackend::with_paths(
            apo_dir.path().to_path_buf(),
            backup_dir.path().to_path_buf(),
        );
        let reloaded = fresh_backend
            .load_latest_backup()
            .expect("load_latest_backup should succeed")
            .expect("latest backup should exist");
        assert_eq!(reloaded, backup);

        // Verify user config.txt lines are preserved and Include: auraeq.txt was appended.
        let applied_main = fs::read_to_string(&main_config_path).expect("read applied config.txt");
        assert!(applied_main.contains("Preamp: -2.0 dB"));
        assert!(applied_main.contains("Include: room_correction.txt"));
        assert!(applied_main.contains(INCLUDE_DIRECTIVE));

        // Verify auraeq.txt contains the expected Equalizer APO directives.
        let applied_aura = fs::read_to_string(&auraeq_path).expect("read applied auraeq.txt");
        assert!(applied_aura.contains("Device: Speakers (Realtek High Definition Audio)"));
        assert!(applied_aura.contains("Preamp: -4.00 dB"));
        assert!(applied_aura.contains("Filter 1: ON LS Fc 45 Hz Gain 5.00 dB"));
        assert!(applied_aura.contains("Filter 5: ON PK Fc 500 Hz Gain -2.00 dB"));
        assert!(applied_aura.contains("Filter 10: ON HS Fc 12000 Hz Gain 3.00 dB"));

        // Bypass -> flat passthrough.
        backend.bypass(true).expect("bypass(true) should succeed");
        assert!(backend.status().bypassed);
        let bypassed_aura = fs::read_to_string(&auraeq_path).expect("read bypassed auraeq.txt");
        assert!(bypassed_aura.contains("# Bypassed — flat passthrough"));
        assert!(bypassed_aura.contains("Preamp: 0.0 dB"));
        assert!(!bypassed_aura.contains("Filter "));

        // Unbypass -> restores active filters.
        backend.bypass(false).expect("bypass(false) should succeed");
        assert!(!backend.status().bypassed);
        let unbypassed_aura = fs::read_to_string(&auraeq_path).expect("read unbypassed auraeq.txt");
        assert!(unbypassed_aura.contains("Filter 1: ON LS Fc 45 Hz Gain 5.00 dB"));
        assert!(unbypassed_aura.contains("Filter 10: ON HS Fc 12000 Hz Gain 3.00 dB"));

        // Restore -> config.txt matches original byte-for-byte, auraeq.txt removed.
        backend
            .restore_system_config(&backup)
            .expect("restore_system_config should succeed");
        assert!(!backend.status().applied);
        assert!(!backend.status().bypassed);
        assert!(backend.status().active_device_id.is_none());

        let restored_main =
            fs::read_to_string(&main_config_path).expect("read restored config.txt");
        assert_eq!(restored_main, original_user_config);
        assert!(
            !auraeq_path.exists(),
            "auraeq.txt did not exist before apply and must be removed on restore"
        );
    }

    #[test]
    fn apply_eq_rejects_feedback_loop_without_touching_files() {
        let apo_dir = TempDir::new().expect("create temp apo config dir");
        let backup_dir = TempDir::new().expect("create temp backup dir");

        let mut backend = EqualizerApoBackend::with_paths(
            apo_dir.path().to_path_buf(),
            backup_dir.path().to_path_buf(),
        );
        let err = backend
            .apply_eq(&EqParameters::flat(), Some("AuraEQ Virtual Sink"))
            .expect_err("feedback loop target must be rejected");
        assert!(matches!(err, AudioError::FeedbackLoopDetected(_)));
        assert!(backend.last_backup().is_none());
        assert!(!apo_dir.path().join(AURAEQ_APO_FILENAME).exists());
        assert!(!apo_dir.path().join(APO_MAIN_CONFIG).exists());
    }

    #[test]
    fn restore_removes_both_files_when_neither_existed_before() {
        let apo_dir = TempDir::new().expect("create temp apo config dir");
        let backup_dir = TempDir::new().expect("create temp backup dir");

        let mut backend = EqualizerApoBackend::with_paths(
            apo_dir.path().to_path_buf(),
            backup_dir.path().to_path_buf(),
        );

        let backup = backend
            .apply_eq(&EqParameters::flat(), None)
            .expect("apply_eq into empty apo dir should succeed");
        assert!(apo_dir.path().join(APO_MAIN_CONFIG).exists());
        assert!(apo_dir.path().join(AURAEQ_APO_FILENAME).exists());

        backend
            .restore_system_config(&backup)
            .expect("restore should remove newly created files");
        assert!(!apo_dir.path().join(APO_MAIN_CONFIG).exists());
        assert!(!apo_dir.path().join(AURAEQ_APO_FILENAME).exists());
    }

    #[test]
    fn is_available_is_honest_on_non_windows() {
        let apo_dir = TempDir::new().expect("create temp apo config dir");
        let backup_dir = TempDir::new().expect("create temp backup dir");
        let backend = EqualizerApoBackend::with_paths(
            apo_dir.path().to_path_buf(),
            backup_dir.path().to_path_buf(),
        );

        #[cfg(not(target_os = "windows"))]
        {
            assert!(!backend.is_available());
            assert!(matches!(
                backend.list_devices(),
                Err(AudioError::BackendUnavailable(_))
            ));
        }

        #[cfg(target_os = "windows")]
        {
            assert!(backend.is_available());
        }
    }

    #[test]
    fn list_persisted_backups_returns_newest_first_and_skips_corrupt() {
        let apo_dir = TempDir::new().expect("temp apo dir");
        let backup_dir = TempDir::new().expect("temp backup dir");

        let mut backend = EqualizerApoBackend::with_paths(
            apo_dir.path().to_path_buf(),
            backup_dir.path().to_path_buf(),
        );
        assert!(backend.list_backups().expect("empty dir").is_empty());

        let b1 = backend.backup_system_config().expect("backup 1");
        let b2 = backend.backup_system_config().expect("backup 2");
        let b3 = backend.backup_system_config().expect("backup 3");

        let corrupt = backup_dir.path().join("broken-manifest");
        fs::create_dir_all(&corrupt).unwrap();
        fs::write(corrupt.join(BACKUP_MANIFEST_FILENAME), "invalid json").unwrap();

        let listed = backend.list_backups().expect("list_backups");
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].id, b3.id);
        assert_eq!(listed[1].id, b2.id);
        assert_eq!(listed[2].id, b1.id);
        assert_eq!(backend.load_latest_backup().unwrap(), Some(b3));
    }
}
