use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("audio backend unavailable: {0}")]
    BackendUnavailable(String),

    #[error("audio device not found: {0}")]
    DeviceNotFound(String),

    #[error("permission denied accessing system audio configuration: {0}")]
    PermissionDenied(String),

    #[error("invalid audio configuration: {0}")]
    ConfigError(String),

    #[error("failed to create system audio config backup: {0}")]
    BackupError(String),

    #[error("failed to restore system audio config backup: {0}")]
    RestoreError(String),

    #[error("feedback loop detected: refusing to target AuraEQ virtual sink '{0}'")]
    FeedbackLoopDetected(String),

    #[error("system audio command failed: {0}")]
    CommandFailed(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
