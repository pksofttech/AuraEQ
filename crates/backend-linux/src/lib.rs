//! Linux PipeWire filter-chain audio backend for AuraEQ.

pub mod config;
pub mod discovery;
pub mod monitor;

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
use aura_audio_core::AURA_SINK_NODE_NAME;
use aura_audio_core::{
    AudioBackend, AudioDevice, AudioError, BackedUpFile, BackendStatus, ConfigBackup, SafetyGuard,
};
use aura_dsp::EqParameters;
use directories::BaseDirs;

pub use config::{
    AURA_OUTPUT_NODE_NAME, AURAEQ_CONF_FILENAME, db_to_linear, generate_pipewire_filter_chain_conf,
    generate_standalone_filter_chain_conf,
};
pub use discovery::{
    SinkInputInfo, discover_pipewire_devices, filter_routable_sink_inputs, is_pipewire_available,
    parse_pactl_short_sinks, parse_pactl_sink_inputs, parse_pw_dump_json,
};
pub use monitor::{LiveAudioMonitor, MONITOR_CHANNELS, MONITOR_SAMPLE_RATE};

const BACKEND_DISPLAY_NAME: &str = "PipeWire Filter-Chain";
const BACKUP_MANIFEST_FILENAME: &str = "manifest.json";
#[cfg(any(target_os = "linux", test))]
const LIVE_RUNTIME_CONF_FILENAME: &str = "auraeq-live.conf";

#[cfg(target_os = "linux")]
const LIVE_NODE_POLL_INTERVAL_MS: u64 = 50;
#[cfg(target_os = "linux")]
const LIVE_NODE_POLL_TIMEOUT_MS: u64 = 2_000;
#[cfg(target_os = "linux")]
const LIVE_NODE_CLEAR_INTERVAL_MS: u64 = 25;
#[cfg(target_os = "linux")]
const LIVE_NODE_CLEAR_TIMEOUT_MS: u64 = 400;

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Maps I/O errors cleanly into `AudioError`, preserving `PermissionDenied`.
fn map_io_error(err: std::io::Error, context: &str) -> AudioError {
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        AudioError::PermissionDenied(format!("{context}: {err}"))
    } else {
        AudioError::Io(err)
    }
}

/// Atomically writes `bytes` to `target_path` using a sibling temporary file + `sync_all` + rename.
fn atomic_write_bytes(target_path: &Path, bytes: &[u8]) -> Result<(), AudioError> {
    let parent = target_path.parent().ok_or_else(|| {
        AudioError::ConfigError(format!(
            "target path has no parent directory: {}",
            target_path.display()
        ))
    })?;

    fs::create_dir_all(parent)
        .map_err(|err| map_io_error(err, &format!("creating {}", parent.display())))?;

    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("auraeq.conf");
    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_path = parent.join(format!(".{file_name}.tmp.{pid}.{seq}"));

    let write_result = (|| -> Result<(), AudioError> {
        let mut file = fs::File::create(&tmp_path)
            .map_err(|err| map_io_error(err, &format!("creating {}", tmp_path.display())))?;
        file.write_all(bytes)
            .map_err(|err| map_io_error(err, &format!("writing {}", tmp_path.display())))?;
        file.sync_all()
            .map_err(|err| map_io_error(err, &format!("syncing {}", tmp_path.display())))?;
        fs::rename(&tmp_path, target_path).map_err(|err| {
            map_io_error(
                err,
                &format!(
                    "renaming {} to {}",
                    tmp_path.display(),
                    target_path.display()
                ),
            )
        })?;
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }

    write_result
}

/// Computes the default PipeWire drop-in config directory and AuraEQ backup directory
/// without touching the filesystem.
fn default_paths() -> (PathBuf, PathBuf) {
    if let Some(base) = BaseDirs::new() {
        let config_dir = base.config_dir().join("pipewire").join("pipewire.conf.d");
        let backup_dir = base
            .data_local_dir()
            .join("auraeq")
            .join("backups")
            .join("pipewire");
        (config_dir, backup_dir)
    } else {
        (
            PathBuf::from(".config/pipewire/pipewire.conf.d"),
            PathBuf::from(".local/share/auraeq/backups/pipewire"),
        )
    }
}

/// Managed runtime state for AuraEQ's live standalone `pipewire -c` filter-chain runner.
#[derive(Default)]
struct LiveRunnerState {
    #[cfg(target_os = "linux")]
    child: Option<std::process::Child>,
    live_node_id: Option<u32>,
    active_topology: Option<config::PipeWireTopology>,
    runtime_conf_path: Option<PathBuf>,
    original_default_sink: Option<String>,
    original_sink_volume_percent: Option<u16>,
}

impl std::fmt::Debug for LiveRunnerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("LiveRunnerState");
        #[cfg(target_os = "linux")]
        s.field(
            "child_pid",
            &self.child.as_ref().map(std::process::Child::id),
        );
        s.field("live_node_id", &self.live_node_id)
            .field("active_topology", &self.active_topology)
            .field("runtime_conf_path", &self.runtime_conf_path)
            .field("original_default_sink", &self.original_default_sink)
            .field(
                "original_sink_volume_percent",
                &self.original_sink_volume_percent,
            )
            .finish()
    }
}

/// Maximum number of key-value parameter pairs per `pw-cli set-param ... Props` call.
/// 12 entries (~350-500 bytes) stays safely below PipeWire 1.0.x's 1024-byte `spa_pod_builder` buffer.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const MAX_PW_CLI_PARAMS_PER_CHUNK: usize = 12;

/// Formats SPA-JSON `Props` payloads for `pw-cli set-param <id> Props <payload>`,
/// chunked to at most `MAX_PW_CLI_PARAMS_PER_CHUNK` key-value pairs per invocation
/// so PipeWire 1.0.x's internal 1024-byte `spa_pod_builder` buffer never overflows.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn build_pw_cli_props_payloads(params: &EqParameters) -> Vec<String> {
    use std::fmt::Write as _;

    let preamp_linear = config::effective_preamp_linear(params);
    let mut entries: Vec<(String, String)> = Vec::with_capacity(aura_dsp::BAND_COUNT * 3 + 9);
    entries.push(("preamp:Gain 1".to_string(), format!("{preamp_linear:.6}")));

    if params.enabled && params.hpf_enabled {
        entries.push(("hpf:Freq".to_string(), format!("{:.1}", params.hpf_freq_hz)));
        entries.push((
            "hpf:Q".to_string(),
            format!("{:.4}", aura_dsp::SHELF_DEFAULT_Q),
        ));
    }
    if params.enabled && params.lpf_enabled {
        entries.push(("lpf:Freq".to_string(), format!("{:.1}", params.lpf_freq_hz)));
        entries.push((
            "lpf:Q".to_string(),
            format!("{:.4}", aura_dsp::SHELF_DEFAULT_Q),
        ));
    }
    for idx in 0..aura_dsp::BAND_COUNT {
        let band_num = idx + 1;
        let kind = params.filter_kinds[idx];
        let freq = params.freqs_hz[idx];
        let q = params.q_factors[idx];
        if kind.uses_gain() {
            let gain = if params.enabled && params.band_enabled[idx] {
                params.gains_db[idx]
            } else {
                0.0
            };
            entries.push((format!("eq_band_{band_num}:Freq"), format!("{freq:.1}")));
            entries.push((format!("eq_band_{band_num}:Gain"), format!("{gain:.2}")));
            entries.push((format!("eq_band_{band_num}:Q"), format!("{q:.4}")));
        } else if params.enabled && params.band_enabled[idx] {
            entries.push((format!("eq_band_{band_num}:Freq"), format!("{freq:.1}")));
            entries.push((format!("eq_band_{band_num}:Q"), format!("{q:.4}")));
        }
    }

    if params.enabled && params.has_active_tone() {
        let norm = |v: f32| if v == 0.0 { 0.0 } else { v };
        entries.push((
            "tone_bass:Gain".to_string(),
            format!("{:.2}", norm(params.tone_bass_db)),
        ));
        entries.push((
            "tone_treble:Gain".to_string(),
            format!("{:.2}", norm(params.tone_treble_db)),
        ));
        entries.push((
            "tone_tilt_low:Gain".to_string(),
            format!("{:.2}", norm(-params.tone_tilt_db)),
        ));
        entries.push((
            "tone_tilt_high:Gain".to_string(),
            format!("{:.2}", norm(params.tone_tilt_db)),
        ));
    }

    entries
        .chunks(MAX_PW_CLI_PARAMS_PER_CHUNK)
        .map(|chunk| {
            let mut spa_params = String::with_capacity(chunk.len() * 32 + 16);
            spa_params.push_str("{ params = [");
            for (key, value) in chunk {
                let _ = write!(spa_params, " \"{key}\" {value}");
            }
            spa_params.push_str(" ] }");
            spa_params
        })
        .collect()
}

/// Checks `pw-cli set-param <id> Props ...` stdout to ensure a non-empty `Props` pod
/// was built rather than silently overflowing into an 8-byte empty `Object: size 8,` pod.
#[cfg(any(target_os = "linux", test))]
fn pw_cli_stdout_applied_props(stdout: &str) -> bool {
    !stdout.contains("Object: size 8,")
        && (stdout.contains("Prop: key") || stdout.trim().is_empty())
}

#[cfg(target_os = "linux")]
fn query_aura_sink_node_id() -> Option<u32> {
    let dump_out = std::process::Command::new("pw-dump").output().ok()?;
    if !dump_out.status.success() {
        return None;
    }
    let raw_json = String::from_utf8_lossy(&dump_out.stdout);
    let id_u64 = discovery::find_node_id_by_name(&raw_json, AURA_SINK_NODE_NAME)?;
    u32::try_from(id_u64).ok()
}

#[cfg(target_os = "linux")]
fn run_pw_cli_set_param(node_id: u32, spa_params: &str) -> bool {
    match std::process::Command::new("pw-cli")
        .args(["set-param", &node_id.to_string(), "Props", spa_params])
        .output()
    {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if pw_cli_stdout_applied_props(&stdout) {
                true
            } else {
                tracing::warn!(
                    "pw-cli returned empty Props pod (buffer overflow?) on node {node_id}: {}",
                    stdout.trim()
                );
                false
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tracing::debug!(
                "pw-cli live set-param on node {node_id} did not apply: {}",
                stderr.trim()
            );
            false
        }
        Err(err) => {
            tracing::debug!("pw-cli unavailable for live update: {err}");
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn run_pw_cli_set_params(node_id: u32, payloads: &[String]) -> bool {
    !payloads.is_empty()
        && payloads
            .iter()
            .all(|payload| run_pw_cli_set_param(node_id, payload))
}

/// Parses `pactl get-sink-volume <sink>` output into a rounded average volume percentage,
/// clamped to `150%`.
#[cfg(any(target_os = "linux", test))]
fn parse_pactl_sink_volume_percent(stdout: &str) -> Option<u16> {
    let mut sum: u64 = 0;
    let mut count: u64 = 0;

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("balance") {
            continue;
        }
        if !(lower.starts_with("volume:") || (line.contains('/') && line.contains('%'))) {
            continue;
        }
        for token in line.split_whitespace() {
            let cleaned = token.trim_end_matches(',');
            if let Some(num_str) = cleaned.strip_suffix('%')
                && let Ok(pct) = num_str.parse::<u32>()
            {
                sum = sum.saturating_add(u64::from(pct));
                count += 1;
            }
        }
    }

    if count == 0 {
        return None;
    }

    let avg = ((sum + (count / 2)) / count).min(150);
    u16::try_from(avg).ok()
}

/// Computes the target `auraeq_sink` volume percentage for a spike-free handoff when normalizing
/// the physical sink to `100%`.
///
/// When `auraeq_sink` is not currently the default sink, ignores any stale volume on `auraeq_sink`
/// (such as `0%`) and matches the physical sink's current level. When `auraeq_sink` is already the
/// default sink, returns `None` if the hardware sink is already at or above `100%`.
#[cfg(any(target_os = "linux", test))]
fn compute_handoff_volume_percent(
    virtual_sink_percent: u16,
    hardware_sink_percent: u16,
    virtual_sink_is_default: bool,
) -> Option<u16> {
    if !virtual_sink_is_default {
        // User is currently listening directly on the physical hardware sink;
        // ignore any stale volume left on an inactive `auraeq_sink` (such as 0%)
        // and match the physical sink's current level cleanly.
        return Some(hardware_sink_percent.min(100));
    }
    if hardware_sink_percent >= 100 {
        return None;
    }
    let combined =
        (u32::from(virtual_sink_percent.min(150)) * u32::from(hardware_sink_percent) + 50) / 100;
    Some(u16::try_from(combined.min(100)).unwrap_or(100))
}

/// Selects a safe hardware sink volume percentage to restore during teardown.
///
/// When `auraeq_sink` is currently the default sink, prefers its current volume (clamped to `100%`)
/// and falls back to the saved original volume. Otherwise, prefers the saved original volume so a
/// stale inactive `auraeq_sink` level (such as `0%`) never overwrites the physical sink.
#[cfg(any(target_os = "linux", test))]
fn select_restore_volume_percent(
    current_virtual_percent: Option<u16>,
    saved_original_percent: Option<u16>,
    virtual_sink_is_default: bool,
) -> Option<u16> {
    let preferred = if virtual_sink_is_default {
        current_virtual_percent.or(saved_original_percent)
    } else {
        saved_original_percent.or(current_virtual_percent)
    };
    preferred.map(|pct| pct.min(100))
}

#[cfg(target_os = "linux")]
fn query_pactl_default_sink() -> Option<String> {
    let out = std::process::Command::new("pactl")
        .args(["get-default-sink"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sink = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sink.is_empty() { None } else { Some(sink) }
}

#[cfg(target_os = "linux")]
fn set_pactl_sink_mute(sink_name: &str, muted: bool) -> bool {
    let mute_arg = if muted { "1" } else { "0" };
    match std::process::Command::new("pactl")
        .args(["set-sink-mute", sink_name, mute_arg])
        .output()
    {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(
                sink = sink_name,
                muted,
                "pactl set-sink-mute failed: {}",
                stderr.trim()
            );
            false
        }
        Err(err) => {
            tracing::warn!(
                sink = sink_name,
                muted,
                "failed to invoke pactl set-sink-mute: {err}"
            );
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn query_pactl_sink_volume_percent(sink_name: &str) -> Option<u16> {
    let out = std::process::Command::new("pactl")
        .args(["get-sink-volume", sink_name])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_pactl_sink_volume_percent(&stdout)
}

#[cfg(target_os = "linux")]
fn set_pactl_sink_volume_percent(sink_name: &str, volume_percent: u16) -> bool {
    let volume_arg = format!("{volume_percent}%");
    match std::process::Command::new("pactl")
        .args(["set-sink-volume", sink_name, &volume_arg])
        .output()
    {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(
                sink = sink_name,
                volume_percent,
                "pactl set-sink-volume failed: {}",
                stderr.trim()
            );
            false
        }
        Err(err) => {
            tracing::warn!(
                sink = sink_name,
                volume_percent,
                "failed to invoke pactl set-sink-volume: {err}"
            );
            false
        }
    }
}

/// Formats left/right channel volume percentage strings for `pactl set-sink-volume <sink> <l%> <r%>`
/// using AuraEQ's attenuation-only stereo balance pan law.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn format_pactl_balance_volumes(balance: f32, enabled: bool) -> (String, String) {
    if !enabled {
        return ("100%".to_string(), "100%".to_string());
    }
    let mut params = EqParameters::flat();
    params.set_balance(balance);
    let (l, r) = params.balance_gains();
    let l_pct = (l * 100.0).round().clamp(0.0, 100.0) as u16;
    let r_pct = (r * 100.0).round().clamp(0.0, 100.0) as u16;
    (format!("{l_pct}%"), format!("{r_pct}%"))
}

/// Best-effort stereo balance application via `pactl set-sink-volume <sink> <l%> <r%>`.
#[cfg(target_os = "linux")]
fn apply_pactl_sink_balance(sink_name: &str, params: &EqParameters) {
    let (left_vol, right_vol) = format_pactl_balance_volumes(params.balance, params.enabled);
    match std::process::Command::new("pactl")
        .args(["set-sink-volume", sink_name, &left_vol, &right_vol])
        .output()
    {
        Ok(out) if out.status.success() => {
            tracing::debug!(
                sink = sink_name,
                left_vol,
                right_vol,
                "applied stereo balance via pactl"
            );
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(
                sink = sink_name,
                left_vol,
                right_vol,
                "pactl set-sink-volume balance failed: {}",
                stderr.trim()
            );
        }
        Err(err) => {
            tracing::debug!(
                sink = sink_name,
                left_vol,
                right_vol,
                "pactl unavailable for stereo balance update: {err}"
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn set_pactl_default_sink(sink_name: &str) -> bool {
    match std::process::Command::new("pactl")
        .args(["set-default-sink", sink_name])
        .output()
    {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(
                sink = sink_name,
                "pactl set-default-sink failed: {}",
                stderr.trim()
            );
            false
        }
        Err(err) => {
            tracing::warn!(
                sink = sink_name,
                "failed to invoke pactl set-default-sink: {err}"
            );
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn move_routable_sink_inputs(target_sink: &str, exclude_pid: Option<u32>) -> usize {
    let Ok(out) = std::process::Command::new("pactl")
        .args(["list", "sink-inputs"])
        .output()
    else {
        tracing::debug!("pactl list sink-inputs could not be executed");
        return 0;
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        tracing::debug!("pactl list sink-inputs failed: {}", stderr.trim());
        return 0;
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let inputs = parse_pactl_sink_inputs(&stdout);
    let routable = filter_routable_sink_inputs(&inputs, exclude_pid);

    let mut moved = 0_usize;
    for stream_id in routable {
        let app_name =
            inputs
                .iter()
                .find(|input| input.id == stream_id)
                .map_or("unknown", |input| {
                    if !input.app_name.is_empty() {
                        input.app_name.as_str()
                    } else if !input.node_name.is_empty() {
                        input.node_name.as_str()
                    } else {
                        "unknown"
                    }
                });

        match std::process::Command::new("pactl")
            .args(["move-sink-input", &stream_id.to_string(), target_sink])
            .output()
        {
            Ok(res) if res.status.success() => {
                moved += 1;
                tracing::info!(
                    stream_id,
                    app_name,
                    target_sink,
                    "routed playback stream to PipeWire sink"
                );
            }
            Ok(res) => {
                let stderr = String::from_utf8_lossy(&res.stderr);
                tracing::debug!(
                    stream_id,
                    app_name,
                    target_sink,
                    "pactl move-sink-input did not move stream: {}",
                    stderr.trim()
                );
            }
            Err(err) => {
                tracing::debug!(
                    stream_id,
                    app_name,
                    target_sink,
                    "pactl move-sink-input error: {err}"
                );
            }
        }
    }

    moved
}

#[cfg(target_os = "linux")]
fn stop_child_process(child: &mut Option<std::process::Child>) {
    if let Some(mut proc) = child.take() {
        let _ = proc.kill();
        let _ = proc.wait();
    }
}

/// PipeWire filter-chain `AudioBackend` implementation for Linux.
#[derive(Debug)]
pub struct PipeWireBackend {
    config_dir: PathBuf,
    backup_dir: PathBuf,
    dry_run_no_reload: bool,
    applied: bool,
    bypassed: bool,
    active_device_id: Option<String>,
    last_params: Option<EqParameters>,
    last_backup: Option<ConfigBackup>,
    status_detail: String,
    live_runner: Arc<Mutex<LiveRunnerState>>,
}

impl Default for PipeWireBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PipeWireBackend {
    /// Creates a new `PipeWireBackend` targeting the standard user PipeWire drop-in directory
    /// (`~/.config/pipewire/pipewire.conf.d`) and backup folder (`~/.local/share/auraeq/backups/pipewire`).
    ///
    /// This constructor does not touch the filesystem or spawn external commands.
    #[must_use]
    pub fn new() -> Self {
        let (config_dir, backup_dir) = default_paths();
        Self::with_paths(config_dir, backup_dir, false)
    }

    /// Creates a `PipeWireBackend` with explicit config and backup directories.
    ///
    /// Set `dry_run_no_reload = true` in tests or preview workflows so PipeWire is never
    /// queried for live updates or reloaded.
    #[must_use]
    pub fn with_paths(config_dir: PathBuf, backup_dir: PathBuf, dry_run_no_reload: bool) -> Self {
        Self {
            config_dir,
            backup_dir,
            dry_run_no_reload,
            applied: false,
            bypassed: false,
            active_device_id: None,
            last_params: None,
            last_backup: None,
            status_detail: "Ready".to_string(),
            live_runner: Arc::new(Mutex::new(LiveRunnerState::default())),
        }
    }

    /// Returns the directory where `99-auraeq-filter-chain.conf` is written.
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// Returns the directory where PipeWire config backups and manifests are stored.
    #[must_use]
    pub fn backup_dir(&self) -> &Path {
        &self.backup_dir
    }

    /// Returns the full path of AuraEQ's PipeWire drop-in configuration file.
    #[must_use]
    pub fn config_file_path(&self) -> PathBuf {
        self.config_dir.join(AURAEQ_CONF_FILENAME)
    }

    /// Returns the path used for the standalone live `pipewire -c` runtime configuration file.
    #[cfg(any(target_os = "linux", test))]
    #[must_use]
    fn runtime_conf_path(&self) -> PathBuf {
        self.backup_dir
            .parent()
            .map_or_else(|| self.backup_dir.join("runtime"), |p| p.join("runtime"))
            .join(LIVE_RUNTIME_CONF_FILENAME)
    }

    /// Returns the most recent backup created by this backend instance, if any.
    #[must_use]
    pub fn last_backup(&self) -> Option<&ConfigBackup> {
        self.last_backup.as_ref()
    }

    /// Scans `backup_dir` for persisted `manifest.json` snapshots and returns all valid backups
    /// sorted newest-first.
    pub fn list_persisted_backups(&self) -> Result<Vec<ConfigBackup>, AudioError> {
        if !self.backup_dir.exists() {
            return Ok(Vec::new());
        }

        let entries = fs::read_dir(&self.backup_dir).map_err(|err| {
            map_io_error(
                err,
                &format!("reading backup directory {}", self.backup_dir.display()),
            )
        })?;

        let mut backups = Vec::new();
        for entry_res in entries {
            let entry = entry_res.map_err(|err| {
                map_io_error(
                    err,
                    &format!("iterating backup directory {}", self.backup_dir.display()),
                )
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
                        tracing::warn!(
                            path = %manifest_path.display(),
                            error = %err,
                            "skipping unreadable PipeWire backup manifest"
                        );
                    }
                },
                Err(err) => {
                    tracing::warn!(
                        path = %manifest_path.display(),
                        error = %err,
                        "failed to read PipeWire backup manifest"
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

    /// Scans `backup_dir` for persisted `manifest.json` files and loads the newest backup.
    pub fn load_latest_backup(&self) -> Result<Option<ConfigBackup>, AudioError> {
        Ok(self.list_persisted_backups()?.into_iter().next())
    }

    /// Explicitly restarts the user PipeWire service (`systemctl --user restart pipewire pipewire-pulse`)
    /// so PipeWire loads a newly installed or removed drop-in `.conf` file.
    ///
    /// Never called automatically by `apply_eq` or tests.
    pub fn restart_pipewire_service(&self) -> Result<String, AudioError> {
        if self.dry_run_no_reload {
            return Ok("Dry-run mode: skipped PipeWire service restart".to_string());
        }

        #[cfg(target_os = "linux")]
        {
            let output = std::process::Command::new("systemctl")
                .args(["--user", "restart", "pipewire", "pipewire-pulse"])
                .output()
                .map_err(|err| {
                    AudioError::CommandFailed(format!(
                        "failed to invoke systemctl --user restart pipewire: {err}"
                    ))
                })?;

            if output.status.success() {
                Ok("PipeWire user service restarted successfully".to_string())
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Err(AudioError::CommandFailed(format!(
                    "systemctl --user restart pipewire failed: {}",
                    stderr.trim()
                )))
            }
        }

        #[cfg(not(target_os = "linux"))]
        {
            Err(AudioError::BackendUnavailable(
                "PipeWire service restart is only available on Linux".to_string(),
            ))
        }
    }

    /// Captures the current non-virtual default hardware sink without ever returning `auraeq_sink`.
    fn capture_hardware_default_sink(&self) -> Option<String> {
        if let Ok(Some(dev)) = self.default_device()
            && !dev.is_aura_virtual_sink
            && !SafetyGuard::is_aura_virtual_node(&dev.id)
        {
            return Some(dev.id);
        }

        self.list_devices()
            .ok()?
            .into_iter()
            .find(|d| !d.is_aura_virtual_sink && !SafetyGuard::is_aura_virtual_node(&d.id))
            .map(|d| d.id)
    }

    /// Attempts a fast, non-destructive live parameter update via `pw-cli` using the cached
    /// `auraeq_sink` node ID, falling back to `pw-dump` lookup only if the cache is empty or stale.
    #[cfg(target_os = "linux")]
    fn try_live_update_pipewire(&self, params: &EqParameters) -> bool {
        if self.dry_run_no_reload {
            return false;
        }

        let payloads = build_pw_cli_props_payloads(params);

        let cached_id = self
            .live_runner
            .lock()
            .ok()
            .and_then(|state| state.live_node_id);

        if let Some(node_id) = cached_id
            && run_pw_cli_set_params(node_id, &payloads)
        {
            return true;
        }

        let fresh_id = query_aura_sink_node_id();
        if let Ok(mut state) = self.live_runner.lock() {
            state.live_node_id = fresh_id;
        }

        match fresh_id {
            Some(node_id) if Some(node_id) != cached_id => {
                run_pw_cli_set_params(node_id, &payloads)
            }
            _ => false,
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn try_live_update_pipewire(&self, _params: &EqParameters) -> bool {
        false
    }

    /// Returns whether AuraEQ can safely respawn/activate a standalone live filter-chain on
    /// topology changes without colliding with an externally managed `auraeq_sink` node.
    fn can_activate_for_topology_change(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            let owns_managed_child = self
                .live_runner
                .lock()
                .ok()
                .is_some_and(|s| s.child.is_some());
            owns_managed_child || query_aura_sink_node_id().is_none()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    /// Ensures the standalone `pipewire -c` filter-chain runner is alive and routes active
    /// playback streams (e.g., Chromium/Firefox/YouTube) into `auraeq_sink`.
    #[cfg(target_os = "linux")]
    fn activate_live_pipewire(
        &mut self,
        sanitized: &EqParameters,
        target_device_id: Option<&str>,
        target_changed: bool,
        original_default_sink: Option<&str>,
    ) -> Result<(), AudioError> {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        if self.dry_run_no_reload {
            return Ok(());
        }

        // Reap any previously spawned child that has already exited on its own.
        if let Ok(mut state) = self.live_runner.lock()
            && let Some(child) = state.child.as_mut()
            && matches!(child.try_wait(), Ok(Some(_)))
        {
            state.child = None;
            state.live_node_id = None;
            state.active_topology = None;
        }

        // If user selected "System Default Output", pin playback.props.target.object to the
        // captured physical hardware sink so switching default sink to `auraeq_sink` never
        // causes WirePlumber to loop `auraeq_output` back onto `auraeq_sink`.
        let effective_target = target_device_id
            .or(original_default_sink)
            .filter(|id| !SafetyGuard::is_aura_virtual_node(id));

        let next_topology = config::topology_for_params(sanitized);
        let (owns_managed_child, topology_changed) =
            self.live_runner.lock().ok().map_or((false, true), |s| {
                (s.child.is_some(), s.active_topology != Some(next_topology))
            });
        let existing_node_id = query_aura_sink_node_id();
        // Only spawn a standalone `pipewire -c` when no `auraeq_sink` exists yet, or when
        // AuraEQ owns the running child process (so stopping it actually removes the old node).
        // Never spawn a second `pipewire -c` alongside a system-managed `auraeq_sink`.
        let needs_spawn = existing_node_id.is_none()
            || (owns_managed_child && (target_changed || topology_changed));
        let discovered_or_existing: Option<u32>;

        if needs_spawn {
            // Stop any prior managed runner cleanly before starting a fresh one.
            if let Ok(mut state) = self.live_runner.lock() {
                stop_child_process(&mut state.child);
                state.live_node_id = None;
                state.active_topology = None;
            }

            if owns_managed_child {
                let clear_deadline =
                    Instant::now() + Duration::from_millis(LIVE_NODE_CLEAR_TIMEOUT_MS);
                while query_aura_sink_node_id().is_some() && Instant::now() < clear_deadline {
                    std::thread::sleep(Duration::from_millis(LIVE_NODE_CLEAR_INTERVAL_MS));
                }
            }

            let standalone_conf =
                generate_standalone_filter_chain_conf(sanitized, effective_target)?;
            let runtime_path = self.runtime_conf_path();
            atomic_write_bytes(&runtime_path, standalone_conf.as_bytes())?;

            let mut spawned_child = match Command::new("pipewire")
                .arg("-c")
                .arg(&runtime_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => child,
                Err(err) => {
                    let _ = fs::remove_file(&runtime_path);
                    self.status_detail = format!(
                        "Written to {}. Live PipeWire activation unavailable ({err}); restart PipeWire to load drop-in config.",
                        self.config_file_path().display()
                    );
                    return Ok(());
                }
            };

            let deadline = Instant::now() + Duration::from_millis(LIVE_NODE_POLL_TIMEOUT_MS);
            let mut discovered_id: Option<u32> = None;

            loop {
                if let Some(node_id) = query_aura_sink_node_id() {
                    discovered_id = Some(node_id);
                    break;
                }

                if let Ok(Some(exit_status)) = spawned_child.try_wait() {
                    tracing::warn!(
                        %exit_status,
                        "standalone pipewire filter-chain exited prematurely"
                    );
                    break;
                }

                if Instant::now() >= deadline {
                    break;
                }

                std::thread::sleep(Duration::from_millis(LIVE_NODE_POLL_INTERVAL_MS));
            }

            if let Some(node_id) = discovered_id {
                if let Ok(mut state) = self.live_runner.lock() {
                    state.child = Some(spawned_child);
                    state.live_node_id = Some(node_id);
                    state.active_topology = Some(next_topology);
                    state.runtime_conf_path = Some(runtime_path);
                }
                discovered_or_existing = Some(node_id);
            } else {
                let _ = spawned_child.kill();
                let _ = spawned_child.wait();
                let _ = fs::remove_file(&runtime_path);
                self.status_detail = format!(
                    "Written to {}. Timed out waiting for {AURA_SINK_NODE_NAME} in PipeWire; restart PipeWire manually to activate.",
                    self.config_file_path().display()
                );
                return Ok(());
            }
        } else {
            if let Ok(mut state) = self.live_runner.lock() {
                state.live_node_id = existing_node_id;
                state.active_topology = Some(next_topology);
            }
            discovered_or_existing = existing_node_id;
        }

        let runner_pid = self
            .live_runner
            .lock()
            .ok()
            .and_then(|state| state.child.as_ref().map(std::process::Child::id));

        let virtual_is_default =
            query_pactl_default_sink().is_some_and(|s| s == AURA_SINK_NODE_NAME);

        let handoff_plan = effective_target.and_then(|hw_sink| {
            let hw_pct = query_pactl_sink_volume_percent(hw_sink)?;
            if let Ok(mut state) = self.live_runner.lock()
                && state.original_sink_volume_percent.is_none()
            {
                state.original_sink_volume_percent = Some(hw_pct);
            }
            let aura_pct = query_pactl_sink_volume_percent(AURA_SINK_NODE_NAME).unwrap_or(100);
            compute_handoff_volume_percent(aura_pct, hw_pct, virtual_is_default)
                .map(|target_aura_pct| (hw_sink, hw_pct, target_aura_pct))
        });

        // Never route streams into a muted `auraeq_sink`.
        let _ = set_pactl_sink_mute(AURA_SINK_NODE_NAME, false);

        let aura_volume_prepared = match handoff_plan {
            Some((_, _, target_aura_pct)) => {
                set_pactl_sink_volume_percent(AURA_SINK_NODE_NAME, target_aura_pct)
            }
            None => false,
        };

        let _ = set_pactl_default_sink(AURA_SINK_NODE_NAME);
        let routed_count = move_routable_sink_inputs(AURA_SINK_NODE_NAME, runner_pid);
        let _ = self.try_live_update_pipewire(sanitized);

        if aura_volume_prepared
            && let Some((hw_sink, hw_pct, target_aura_pct)) = handoff_plan
            && hw_pct < 100
            && set_pactl_sink_volume_percent(hw_sink, 100)
        {
            tracing::info!(
                hw_sink,
                previous_hw_volume_percent = hw_pct,
                aura_volume_percent = target_aura_pct,
                "normalized physical sink to 100% and handed off volume control to auraeq_sink"
            );
        }

        tracing::info!(
            node_id = ?discovered_or_existing,
            routed_streams = routed_count,
            target = ?effective_target,
            "PipeWire live filter-chain activated"
        );

        self.status_detail = format!(
            "Live PipeWire filter-chain active (routed {routed_count} stream(s) to {AURA_SINK_NODE_NAME})"
        );
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    fn activate_live_pipewire(
        &mut self,
        _sanitized: &EqParameters,
        _target_device_id: Option<&str>,
        _target_changed: bool,
        _original_default_sink: Option<&str>,
    ) -> Result<(), AudioError> {
        self.status_detail = format!(
            "Written to {} (live PipeWire activation is only available on Linux)",
            self.config_file_path().display()
        );
        Ok(())
    }

    /// Gracefully restores active streams and default sink back to a physical hardware sink,
    /// then terminates any managed standalone `pipewire -c` process and removes `auraeq-live.conf`.
    #[cfg(target_os = "linux")]
    fn teardown_live_pipewire(
        &self,
        backup_original_sink: Option<&str>,
        backup_original_volume: Option<u16>,
        only_if_child_running: bool,
    ) {
        if self.dry_run_no_reload {
            return;
        }

        let (mut child, runtime_path, stored_original_sink, stored_original_volume) = {
            let Ok(mut state) = self.live_runner.lock() else {
                return;
            };
            if only_if_child_running && state.child.is_none() {
                return;
            }
            state.live_node_id = None;
            state.active_topology = None;
            (
                state.child.take(),
                state.runtime_conf_path.take(),
                state.original_default_sink.take(),
                state.original_sink_volume_percent.take(),
            )
        };

        let runner_pid = child.as_ref().map(std::process::Child::id);

        let restore_sink = backup_original_sink
            .map(str::trim)
            .filter(|s| !s.is_empty() && !SafetyGuard::is_aura_virtual_node(s))
            .map(ToString::to_string)
            .or_else(|| {
                stored_original_sink
                    .filter(|s| !s.trim().is_empty() && !SafetyGuard::is_aura_virtual_node(s))
            })
            .or_else(|| {
                discovery::discover_pipewire_devices()
                    .ok()
                    .and_then(|devs| {
                        devs.into_iter()
                            .find(|d| {
                                !d.is_aura_virtual_sink && !SafetyGuard::is_aura_virtual_node(&d.id)
                            })
                            .map(|d| d.id)
                    })
            });

        let virtual_is_default =
            query_pactl_default_sink().is_some_and(|s| s == AURA_SINK_NODE_NAME);
        let current_aura_vol = query_pactl_sink_volume_percent(AURA_SINK_NODE_NAME);
        let restore_vol = select_restore_volume_percent(
            current_aura_vol,
            backup_original_volume.or(stored_original_volume),
            virtual_is_default,
        );

        if let Some(ref sink) = restore_sink {
            if let Some(vol_pct) = restore_vol {
                let _ = set_pactl_sink_volume_percent(sink, vol_pct);
            }
            let _ = set_pactl_default_sink(sink);
            let _ = move_routable_sink_inputs(sink, runner_pid);
        }

        stop_child_process(&mut child);

        if let Some(path) = runtime_path {
            let _ = fs::remove_file(path);
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn teardown_live_pipewire(
        &self,
        _backup_original_sink: Option<&str>,
        _backup_original_volume: Option<u16>,
        _only_if_child_running: bool,
    ) {
    }
}

impl Drop for PipeWireBackend {
    fn drop(&mut self) {
        // Only tear down if this backend spawned a live runner (and never in dry-run/test mode).
        self.teardown_live_pipewire(None, None, true);
    }
}

impl AudioBackend for PipeWireBackend {
    fn name(&self) -> &str {
        BACKEND_DISPLAY_NAME
    }

    fn is_available(&self) -> bool {
        discovery::is_pipewire_available()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, AudioError> {
        discovery::discover_pipewire_devices()
    }

    fn default_device(&self) -> Result<Option<AudioDevice>, AudioError> {
        let devices = self.list_devices()?;
        if let Some(dev) = devices
            .iter()
            .find(|d| d.is_default && !d.is_aura_virtual_sink)
        {
            return Ok(Some(dev.clone()));
        }
        if let Some(dev) = devices.iter().find(|d| d.is_default) {
            return Ok(Some(dev.clone()));
        }
        Ok(devices.into_iter().find(|d| !d.is_aura_virtual_sink))
    }

    fn status(&self) -> BackendStatus {
        BackendStatus {
            backend_name: self.name().to_string(),
            available: self.is_available(),
            applied: self.applied,
            bypassed: self.bypassed,
            active_device_id: self.active_device_id.clone(),
            last_backup_id: self.last_backup.as_ref().map(|b| b.id.clone()),
            detail: self.status_detail.clone(),
        }
    }

    fn preview_config(
        &self,
        params: &EqParameters,
        target_device_id: Option<&str>,
    ) -> Result<String, AudioError> {
        generate_pipewire_filter_chain_conf(params, target_device_id)
    }

    fn backup_system_config(&mut self) -> Result<ConfigBackup, AudioError> {
        fs::create_dir_all(&self.backup_dir).map_err(|err| {
            AudioError::BackupError(format!(
                "failed to create backup root {}: {err}",
                self.backup_dir.display()
            ))
        })?;

        let original_default_sink = if self.dry_run_no_reload {
            None
        } else {
            let existing = self
                .live_runner
                .lock()
                .ok()
                .and_then(|state| state.original_default_sink.clone());

            if existing.is_some() {
                existing
            } else {
                let captured = self.capture_hardware_default_sink();
                if let Some(ref sink) = captured
                    && let Ok(mut state) = self.live_runner.lock()
                {
                    state.original_default_sink = Some(sink.clone());
                }
                captured
            }
        };

        let original_sink_volume_percent = if self.dry_run_no_reload {
            None
        } else {
            let existing = self
                .live_runner
                .lock()
                .ok()
                .and_then(|state| state.original_sink_volume_percent);

            if existing.is_some() {
                existing
            } else {
                #[cfg(target_os = "linux")]
                {
                    let captured = original_default_sink
                        .as_deref()
                        .and_then(query_pactl_sink_volume_percent);
                    if let Some(vol_pct) = captured
                        && let Ok(mut state) = self.live_runner.lock()
                    {
                        state.original_sink_volume_percent = Some(vol_pct);
                    }
                    captured
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None
                }
            }
        };

        let mut backup = ConfigBackup::new(
            self.name(),
            Vec::new(),
            "Pre-apply backup of PipeWire AuraEQ filter-chain config",
        )
        .with_original_default_sink(original_default_sink)
        .with_original_sink_volume_percent(original_sink_volume_percent);

        // Guarantee a unique backup folder even if invoked twice in the same millisecond.
        let base_id = backup.id.clone();
        let mut suffix = 1_u32;
        while self.backup_dir.join(&backup.id).exists() {
            backup.id = format!("{base_id}-{suffix}");
            suffix = suffix.saturating_add(1);
        }

        let backup_folder = self.backup_dir.join(&backup.id);
        fs::create_dir_all(&backup_folder).map_err(|err| {
            AudioError::BackupError(format!(
                "failed to create backup folder {}: {err}",
                backup_folder.display()
            ))
        })?;

        let original_path = self.config_file_path();
        let backup_file_path = backup_folder.join(AURAEQ_CONF_FILENAME);
        let existed = original_path.exists();

        if existed {
            fs::copy(&original_path, &backup_file_path).map_err(|err| {
                AudioError::BackupError(format!(
                    "failed to copy {} to {}: {err}",
                    original_path.display(),
                    backup_file_path.display()
                ))
            })?;
        }

        backup.files.push(BackedUpFile {
            original_path,
            backup_path: backup_file_path,
            existed,
        });

        let manifest_path = backup_folder.join(BACKUP_MANIFEST_FILENAME);
        let manifest_json = serde_json::to_string_pretty(&backup).map_err(|err| {
            AudioError::BackupError(format!("failed to serialize backup manifest: {err}"))
        })?;
        atomic_write_bytes(&manifest_path, manifest_json.as_bytes()).map_err(|err| {
            AudioError::BackupError(format!(
                "failed to write backup manifest {}: {err}",
                manifest_path.display()
            ))
        })?;

        self.last_backup = Some(backup.clone());
        Ok(backup)
    }

    fn apply_eq(
        &mut self,
        params: &EqParameters,
        target_device_id: Option<&str>,
    ) -> Result<ConfigBackup, AudioError> {
        // Validate parameters and target device BEFORE touching disk or creating a backup.
        let sanitized = SafetyGuard::validate_params(params)?;
        let rendered_conf = generate_pipewire_filter_chain_conf(&sanitized, target_device_id)?;

        let target_trimmed = target_device_id.map(|s| s.trim().to_string());
        let target_changed = self.active_device_id != target_trimmed;

        // Always create a backup first before modifying configuration files.
        let backup = self.backup_system_config()?;

        let target_path = self.config_file_path();
        atomic_write_bytes(&target_path, rendered_conf.as_bytes())?;

        self.applied = true;
        self.bypassed = !sanitized.enabled;
        self.active_device_id = target_trimmed;
        self.last_params = Some(sanitized.clone());

        if self.dry_run_no_reload {
            self.status_detail = format!(
                "Written to {} (dry-run mode, reload skipped)",
                target_path.display()
            );
        } else {
            self.activate_live_pipewire(
                &sanitized,
                target_device_id,
                target_changed,
                backup.original_default_sink.as_deref(),
            )?;
            #[cfg(target_os = "linux")]
            if sanitized.enabled && sanitized.balance.abs() >= 0.005 {
                apply_pactl_sink_balance(AURA_SINK_NODE_NAME, &sanitized);
            }
        }

        Ok(backup)
    }

    fn restore_system_config(&mut self, backup: &ConfigBackup) -> Result<(), AudioError> {
        if !self.dry_run_no_reload {
            self.teardown_live_pipewire(
                backup.original_default_sink.as_deref(),
                backup.original_sink_volume_percent,
                false,
            );
        }

        for entry in &backup.files {
            if entry.existed {
                if !entry.backup_path.is_file() {
                    return Err(AudioError::RestoreError(format!(
                        "backup file missing: {}",
                        entry.backup_path.display()
                    )));
                }
                let bytes = fs::read(&entry.backup_path).map_err(|err| {
                    AudioError::RestoreError(format!(
                        "failed to read backup file {}: {err}",
                        entry.backup_path.display()
                    ))
                })?;
                atomic_write_bytes(&entry.original_path, &bytes).map_err(|err| {
                    AudioError::RestoreError(format!(
                        "failed to restore {}: {err}",
                        entry.original_path.display()
                    ))
                })?;
            } else if entry.original_path.exists() {
                fs::remove_file(&entry.original_path).map_err(|err| {
                    AudioError::RestoreError(format!(
                        "failed to remove {}: {err}",
                        entry.original_path.display()
                    ))
                })?;
            }
        }

        self.applied = false;
        self.bypassed = false;
        self.active_device_id = None;
        self.status_detail = format!("Restored PipeWire configuration from backup {}", backup.id);
        Ok(())
    }

    fn bypass(&mut self, bypassed: bool) -> Result<(), AudioError> {
        if !self.applied {
            self.bypassed = bypassed;
            if let Some(params) = self.last_params.as_mut() {
                params.enabled = !bypassed;
            }
            self.status_detail = if bypassed {
                "Bypassed (no active PipeWire config written)".to_string()
            } else {
                "Ready".to_string()
            };
            return Ok(());
        }

        let mut params = self.last_params.clone().unwrap_or_else(EqParameters::flat);
        let prev_balance = params.balance;
        params.enabled = !bypassed;

        let target = self.active_device_id.as_deref();
        let rendered_conf = generate_pipewire_filter_chain_conf(&params, target)?;
        let target_path = self.config_file_path();
        atomic_write_bytes(&target_path, rendered_conf.as_bytes())?;

        self.bypassed = bypassed;
        self.last_params = Some(params.clone());

        if self.dry_run_no_reload {
            self.status_detail = if bypassed {
                format!("Bypassed at {} (dry-run)", target_path.display())
            } else {
                format!("Active at {} (dry-run)", target_path.display())
            };
        } else {
            let next_topology = config::topology_for_params(&params);
            let topology_changed =
                self.live_runner.lock().ok().and_then(|s| s.active_topology) != Some(next_topology);

            if topology_changed && self.can_activate_for_topology_change() {
                let target_owned = self.active_device_id.clone();
                let original_sink = self
                    .live_runner
                    .lock()
                    .ok()
                    .and_then(|s| s.original_default_sink.clone())
                    .or_else(|| {
                        self.last_backup
                            .as_ref()
                            .and_then(|b| b.original_default_sink.clone())
                    });
                self.activate_live_pipewire(
                    &params,
                    target_owned.as_deref(),
                    false,
                    original_sink.as_deref(),
                )?;
                if self.live_runner.lock().ok().and_then(|s| s.active_topology)
                    == Some(next_topology)
                {
                    self.status_detail = if bypassed {
                        "Bypassed live on PipeWire filter-chain".to_string()
                    } else {
                        "Re-enabled live on PipeWire filter-chain".to_string()
                    };
                }
            } else if self.try_live_update_pipewire(&params) {
                self.status_detail = if bypassed {
                    "Bypassed live on PipeWire filter-chain".to_string()
                } else {
                    "Re-enabled live on PipeWire filter-chain".to_string()
                };
            } else {
                self.status_detail = if bypassed {
                    format!("Bypass config written to {}", target_path.display())
                } else {
                    format!("Active config written to {}", target_path.display())
                };
            }

            #[cfg(target_os = "linux")]
            if params.balance.abs() >= 0.005 || prev_balance.abs() >= 0.005 {
                apply_pactl_sink_balance(AURA_SINK_NODE_NAME, &params);
            }
            #[cfg(not(target_os = "linux"))]
            let _ = prev_balance;
        }

        Ok(())
    }

    fn list_backups(&self) -> Result<Vec<ConfigBackup>, AudioError> {
        self.list_persisted_backups()
    }

    fn update_live_params(&mut self, params: &EqParameters) -> Result<bool, AudioError> {
        let sanitized = SafetyGuard::validate_params(params)?;
        let prev_balance_state = self.last_params.as_ref().map(|p| (p.balance, p.enabled));
        self.last_params = Some(sanitized.clone());
        self.bypassed = !sanitized.enabled;

        if self.dry_run_no_reload || !self.applied {
            return Ok(false);
        }

        let next_topology = config::topology_for_params(&sanitized);
        let topology_changed =
            self.live_runner.lock().ok().and_then(|s| s.active_topology) != Some(next_topology);

        let updated = if topology_changed && self.can_activate_for_topology_change() {
            let target_owned = self.active_device_id.clone();
            let rendered_conf =
                generate_pipewire_filter_chain_conf(&sanitized, target_owned.as_deref())?;
            let target_path = self.config_file_path();
            atomic_write_bytes(&target_path, rendered_conf.as_bytes())?;

            let original_sink = self
                .live_runner
                .lock()
                .ok()
                .and_then(|s| s.original_default_sink.clone())
                .or_else(|| {
                    self.last_backup
                        .as_ref()
                        .and_then(|b| b.original_default_sink.clone())
                });
            self.activate_live_pipewire(
                &sanitized,
                target_owned.as_deref(),
                false,
                original_sink.as_deref(),
            )?;
            true
        } else {
            self.try_live_update_pipewire(&sanitized)
        };

        #[cfg(target_os = "linux")]
        {
            let balance_changed = prev_balance_state.is_none_or(|(b, e)| {
                (b - sanitized.balance).abs() >= 0.005 || e != sanitized.enabled
            });
            let involves_nonzero_balance = sanitized.balance.abs() >= 0.005
                || prev_balance_state.is_some_and(|(b, _)| b.abs() >= 0.005);
            if balance_changed && involves_nonzero_balance {
                apply_pactl_sink_balance(AURA_SINK_NODE_NAME, &sanitized);
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = prev_balance_state;

        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use aura_dsp::BAND_COUNT;
    use tempfile::TempDir;

    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn types_implement_send_and_sync() {
        assert_send_sync::<PipeWireBackend>();
        assert_send_sync::<LiveAudioMonitor>();
    }

    #[test]
    fn full_backup_apply_bypass_restore_lifecycle_without_existing_file() {
        let tmp = TempDir::new().expect("tempdir creation should succeed");
        let config_dir = tmp.path().join("pipewire.conf.d");
        let backup_dir = tmp.path().join("backups");

        let mut backend = PipeWireBackend::with_paths(config_dir.clone(), backup_dir.clone(), true);
        let conf_path = backend.config_file_path();
        assert!(!conf_path.exists());
        assert!(backend.load_latest_backup().unwrap().is_none());

        // 1. Apply EQ (creates backup automatically first with existed = false)
        let mut params = EqParameters::flat();
        params.preamp_db = -3.0;
        params.gains_db[0] = 4.5;
        params.gains_db[9] = 2.0;

        let target = "alsa_output.pci-0000_00_1f.3.analog-stereo";
        let backup = backend
            .apply_eq(&params, Some(target))
            .expect("apply_eq should succeed in temp directory");

        assert_eq!(backup.files.len(), 1);
        assert!(!backup.files[0].existed);
        assert!(conf_path.is_file());

        let written = fs::read_to_string(&conf_path).expect("config file should be readable");
        assert!(written.contains("\"Gain\" = 4.50"));
        assert!(written.contains(&format!("target.object = \"{target}\"")));

        let status = backend.status();
        assert!(status.applied);
        assert!(!status.bypassed);
        assert_eq!(status.active_device_id.as_deref(), Some(target));
        assert_eq!(status.last_backup_id.as_deref(), Some(backup.id.as_str()));

        // Verify persisted manifest can be loaded back from disk
        let loaded = backend
            .load_latest_backup()
            .expect("load_latest_backup should succeed")
            .expect("backup manifest must exist");
        assert_eq!(loaded, backup);

        // 2. Bypass preserves target device and zeroes all gains
        backend.bypass(true).expect("bypass(true) should succeed");
        assert!(backend.status().bypassed);
        assert_eq!(backend.status().active_device_id.as_deref(), Some(target));
        let bypassed_conf = fs::read_to_string(&conf_path).unwrap();
        assert!(bypassed_conf.contains("\"Gain 1\" = 1.000000"));
        assert_eq!(bypassed_conf.matches("\"Gain\" = 0.00").count(), BAND_COUNT);
        assert!(bypassed_conf.contains(&format!("target.object = \"{target}\"")));

        // 3. Un-bypass restores active gains and keeps target device
        backend.bypass(false).expect("bypass(false) should succeed");
        assert!(!backend.status().bypassed);
        let unbypassed_conf = fs::read_to_string(&conf_path).unwrap();
        assert!(unbypassed_conf.contains("\"Gain\" = 4.50"));
        assert!(unbypassed_conf.contains(&format!("target.object = \"{target}\"")));

        // 4. Restore removes the created file since existed == false
        backend
            .restore_system_config(&backup)
            .expect("restore should remove newly created config");
        assert!(!conf_path.exists());
        assert!(!backend.status().applied);
        assert!(!backend.status().bypassed);
        assert!(backend.status().active_device_id.is_none());
    }

    #[test]
    fn restore_recovers_preexisting_config_content() {
        let tmp = TempDir::new().expect("tempdir creation should succeed");
        let config_dir = tmp.path().join("pipewire.conf.d");
        let backup_dir = tmp.path().join("backups");
        fs::create_dir_all(&config_dir).unwrap();

        let original_content = "# user custom pipewire filter chain\n";
        let conf_path = config_dir.join(AURAEQ_CONF_FILENAME);
        fs::write(&conf_path, original_content).unwrap();

        let mut backend = PipeWireBackend::with_paths(config_dir, backup_dir, true);

        let mut params = EqParameters::flat();
        params.gains_db[4] = -5.0;
        let backup = backend
            .apply_eq(&params, None)
            .expect("apply_eq should back up existing file and overwrite");

        assert!(backup.files[0].existed);
        let overwritten = fs::read_to_string(&conf_path).unwrap();
        assert!(overwritten.contains("\"Gain\" = -5.00"));

        backend
            .restore_system_config(&backup)
            .expect("restore should bring back original content");

        let restored = fs::read_to_string(&conf_path).unwrap();
        assert_eq!(restored, original_content);
    }

    #[test]
    fn apply_eq_rejects_feedback_loop_without_touching_disk() {
        let tmp = TempDir::new().expect("tempdir creation should succeed");
        let config_dir = tmp.path().join("pipewire.conf.d");
        let backup_dir = tmp.path().join("backups");

        let mut backend = PipeWireBackend::with_paths(config_dir.clone(), backup_dir.clone(), true);
        let params = EqParameters::flat();

        let err = backend
            .apply_eq(&params, Some("auraeq_sink"))
            .expect_err("must reject targeting auraeq_sink");
        assert!(matches!(err, AudioError::FeedbackLoopDetected(_)));
        assert!(!config_dir.exists());
        assert!(!backup_dir.exists());
        assert!(!backend.status().applied);
    }

    #[test]
    fn multiple_backups_create_distinct_manifests_and_load_latest() {
        let tmp = TempDir::new().expect("tempdir creation should succeed");
        let config_dir = tmp.path().join("pipewire.conf.d");
        let backup_dir = tmp.path().join("backups");

        let mut backend = PipeWireBackend::with_paths(config_dir, backup_dir, true);

        let b1 = backend.backup_system_config().unwrap();
        let b2 = backend.backup_system_config().unwrap();
        assert_ne!(b1.id, b2.id);
        assert_eq!(backend.last_backup(), Some(&b2));

        let latest = backend.load_latest_backup().unwrap().unwrap();
        assert_eq!(latest.id, b2.id);
    }

    #[test]
    fn update_live_params_is_safe_and_hermetic_in_dry_run_mode() {
        let tmp = TempDir::new().expect("tempdir creation should succeed");
        let config_dir = tmp.path().join("pipewire.conf.d");
        let backup_dir = tmp.path().join("backups");

        let mut backend = PipeWireBackend::with_paths(config_dir, backup_dir, true);

        // Before apply: returns Ok(false) and never spawns PipeWire tools
        let mut params = EqParameters::flat();
        params.gains_db[0] = 6.0;
        let updated = backend
            .update_live_params(&params)
            .expect("valid params should succeed");
        assert!(!updated);
        assert!(!backend.status().bypassed);

        // Apply in dry-run mode
        let _backup = backend
            .apply_eq(&params, Some("alsa_output.pci-0000_00_1f.3.analog-stereo"))
            .expect("apply_eq should succeed in dry-run mode");

        // After apply in dry-run mode: still returns Ok(false) without spawning pw-cli
        params.enabled = false;
        let updated_after = backend
            .update_live_params(&params)
            .expect("valid bypassed params should succeed in dry-run");
        assert!(!updated_after);
        assert!(backend.status().bypassed);

        // Topology changes in dry-run mode (HPF/LPF/Notch/disabled non-gain band) remain hermetic
        params.enabled = true;
        params.set_hpf(true, 90.0);
        params.set_lpf(true, 15_000.0);
        params.set_band_filter_kind(3, aura_dsp::FilterKind::Notch);
        params.set_band_filter_kind(4, aura_dsp::FilterKind::LowPass);
        params.set_band_enabled(4, false);
        let updated_topo = backend
            .update_live_params(&params)
            .expect("topology change must stay hermetic in dry-run");
        assert!(!updated_topo);
        assert!(!backend.status().bypassed);

        // Runtime standalone config must NOT have been created in dry-run mode
        assert!(!backend.runtime_conf_path().exists());

        // Non-finite parameters must be rejected
        let mut bad = EqParameters::flat();
        bad.gains_db[3] = f32::NAN;
        let err = backend
            .update_live_params(&bad)
            .expect_err("NaN gain must be rejected by update_live_params");
        assert!(matches!(err, AudioError::ConfigError(_)));
    }

    #[test]
    fn build_pw_cli_props_payloads_chunks_safely_and_encodes_all_params() {
        let mut params = EqParameters::flat();
        params.preamp_db = -3.0;
        params.gains_db[0] = 4.5;
        params.freqs_hz[0] = 50.0;
        params.gains_db[9] = -2.25;
        params.set_hpf(true, 85.0);
        params.set_lpf(true, 16_500.0);
        params.set_band_filter_kind(3, aura_dsp::FilterKind::Notch);
        params.set_band_freq(3, 320.0);
        params.set_band_q(3, 5.0);
        params.set_band_filter_kind(4, aura_dsp::FilterKind::HighPass);
        params.set_band_enabled(4, false);
        params.set_band_gain(5, 6.0);
        params.set_band_enabled(5, false);

        let active_payloads = build_pw_cli_props_payloads(&params);
        assert!(active_payloads.len() >= 3);
        for chunk in &active_payloads {
            assert!(chunk.starts_with("{ params = [ "));
            assert!(chunk.ends_with(" ] }"));
            assert!(chunk.matches('"').count() / 2 <= MAX_PW_CLI_PARAMS_PER_CHUNK);
            assert!(chunk.len() < 450);
        }

        let active_joined = active_payloads.join(" ");
        assert!(active_payloads[0].starts_with("{ params = [ \"preamp:Gain 1\" 0.707946"));
        assert!(active_joined.contains("\"hpf:Freq\" 85.0"));
        assert!(active_joined.contains(&format!("\"hpf:Q\" {:.4}", aura_dsp::SHELF_DEFAULT_Q)));
        assert!(active_joined.contains("\"lpf:Freq\" 16500.0"));
        assert!(active_joined.contains(&format!("\"lpf:Q\" {:.4}", aura_dsp::SHELF_DEFAULT_Q)));
        assert!(active_joined.contains("\"eq_band_1:Freq\" 50.0"));
        assert!(active_joined.contains("\"eq_band_1:Gain\" 4.50"));
        assert!(active_joined.contains("\"eq_band_1:Q\""));
        assert!(active_joined.contains("\"eq_band_10:Freq\" 12000.0"));
        assert!(active_joined.contains("\"eq_band_10:Gain\" -2.25"));
        assert!(active_joined.contains("\"eq_band_10:Q\""));
        for band_num in [2, 3, 7, 8, 9] {
            assert!(active_joined.contains(&format!("\"eq_band_{band_num}:Freq\"")));
            assert!(active_joined.contains(&format!("\"eq_band_{band_num}:Gain\"")));
            assert!(active_joined.contains(&format!("\"eq_band_{band_num}:Q\"")));
        }
        // Active Notch band emits Freq + Q, never Gain
        assert!(active_joined.contains("\"eq_band_4:Freq\" 320.0"));
        assert!(active_joined.contains("\"eq_band_4:Q\" 5.0000"));
        assert!(!active_joined.contains("\"eq_band_4:Gain\""));
        // Disabled non-gain band (copy node) is omitted completely
        assert!(!active_joined.contains("eq_band_5:"));
        // Disabled gain band zeroes its Gain
        assert!(active_joined.contains("\"eq_band_6:Freq\" 1000.0"));
        assert!(active_joined.contains("\"eq_band_6:Gain\" 0.00"));

        params.enabled = false;
        let bypassed_payloads = build_pw_cli_props_payloads(&params);
        assert!(bypassed_payloads.len() >= 3);
        for chunk in &bypassed_payloads {
            assert!(chunk.starts_with("{ params = [ "));
            assert!(chunk.ends_with(" ] }"));
            assert!(chunk.matches('"').count() / 2 <= MAX_PW_CLI_PARAMS_PER_CHUNK);
            assert!(chunk.len() < 450);
        }
        let bypassed_joined = bypassed_payloads.join(" ");
        assert!(bypassed_payloads[0].starts_with("{ params = [ \"preamp:Gain 1\" 1.000000"));
        assert!(!bypassed_joined.contains("hpf:Freq"));
        assert!(!bypassed_joined.contains("lpf:Freq"));
        assert!(!bypassed_joined.contains("eq_band_4:"));
        assert!(!bypassed_joined.contains("eq_band_5:"));
        assert_eq!(
            bypassed_joined.matches(":Gain\" 0.00").count(),
            BAND_COUNT - 2
        );
    }

    #[test]
    fn build_pw_cli_props_payloads_includes_master_tone_only_when_active() {
        let flat = EqParameters::flat();
        let flat_joined = build_pw_cli_props_payloads(&flat).join(" ");
        assert!(!flat_joined.contains("tone_bass:Gain"));
        assert!(!flat_joined.contains("tone_treble:Gain"));
        assert!(!flat_joined.contains("tone_tilt_low:Gain"));
        assert!(!flat_joined.contains("tone_tilt_high:Gain"));

        let mut toned = EqParameters::flat();
        toned.set_tone_bass(3.5);
        toned.set_tone_treble(-1.5);
        toned.set_tone_tilt(2.0);
        let payloads = build_pw_cli_props_payloads(&toned);
        for chunk in &payloads {
            assert!(chunk.matches('"').count() / 2 <= MAX_PW_CLI_PARAMS_PER_CHUNK);
            assert!(chunk.len() < 450);
        }
        let joined = payloads.join(" ");
        assert!(joined.contains("\"tone_bass:Gain\" 3.50"));
        assert!(joined.contains("\"tone_treble:Gain\" -1.50"));
        assert!(joined.contains("\"tone_tilt_low:Gain\" -2.00"));
        assert!(joined.contains("\"tone_tilt_high:Gain\" 2.00"));

        toned.enabled = false;
        let bypassed_joined = build_pw_cli_props_payloads(&toned).join(" ");
        assert!(!bypassed_joined.contains("tone_bass:Gain"));
    }

    #[test]
    fn pw_cli_stdout_applied_props_detects_empty_overflow_pod() {
        let overflow_output = "Object: size 8, type Spa:Pod:Object:Param:Props (262146), id Spa:Enum:ParamId:Props (2)\n";
        assert!(!pw_cli_stdout_applied_props(overflow_output));

        let valid_output = "\
Object: size 664, type Spa:Pod:Object:Param:Props (262146), id Spa:Enum:ParamId:Props (2)
  Prop: key Spa:Pod:Object:Param:Props:params (524290), flags 00000000
    Struct: size 640
";
        assert!(pw_cli_stdout_applied_props(valid_output));
        assert!(pw_cli_stdout_applied_props(""));
        assert!(pw_cli_stdout_applied_props("   \n"));
        assert!(!pw_cli_stdout_applied_props(
            "Object: size 16, type Spa:Pod:Object:Param:Props (262146)\n"
        ));
    }

    #[test]
    fn parses_pactl_sink_volume_percent_outputs() {
        let stereo = "\
Volume: front-left: 32768 /  50% / -18.06 dB,   front-right: 32768 /  50% / -18.06 dB
        balance 0.00
";
        assert_eq!(parse_pactl_sink_volume_percent(stereo), Some(50));

        let asymmetric = "\
Volume: front-left: 39321 /  60% / -13.31 dB,   front-right: 26214 /  40% / -23.88 dB
        balance -0.33
";
        assert_eq!(parse_pactl_sink_volume_percent(asymmetric), Some(50));

        let mono = "Volume: mono: 65536 / 100% / 0.00 dB\n";
        assert_eq!(parse_pactl_sink_volume_percent(mono), Some(100));

        let over_100 = "Volume: front-left: 108134 / 165% / 13.05 dB,   front-right: 108134 / 165% / 13.05 dB\n";
        assert_eq!(parse_pactl_sink_volume_percent(over_100), Some(150));

        assert_eq!(parse_pactl_sink_volume_percent(""), None);
        assert_eq!(parse_pactl_sink_volume_percent("   \n\t "), None);
        assert_eq!(parse_pactl_sink_volume_percent("balance 0.00\n"), None);
        assert_eq!(
            parse_pactl_sink_volume_percent("Volume: front-left: invalid\n"),
            None
        );
    }

    #[test]
    fn computes_spike_free_handoff_volume_percent() {
        // Inactive `auraeq_sink` (not default): ignore stale volume (including 0%) and match hw.
        assert_eq!(compute_handoff_volume_percent(0, 60, false), Some(60));
        assert_eq!(compute_handoff_volume_percent(0, 100, false), Some(100));
        assert_eq!(compute_handoff_volume_percent(0, 115, false), Some(100));
        assert_eq!(compute_handoff_volume_percent(88, 46, false), Some(46));

        // Active `auraeq_sink` (already default): combine levels cleanly when hw < 100%.
        assert_eq!(compute_handoff_volume_percent(100, 46, true), Some(46));
        assert_eq!(compute_handoff_volume_percent(88, 46, true), Some(40));
        assert_eq!(compute_handoff_volume_percent(80, 100, true), None);
        assert_eq!(compute_handoff_volume_percent(80, 115, true), None);
        assert_eq!(compute_handoff_volume_percent(100, 0, true), Some(0));
        assert_eq!(compute_handoff_volume_percent(150, 80, true), Some(100));
    }

    #[test]
    fn selects_safe_restore_volume_percent() {
        // Active `auraeq_sink` (default): prefer current virtual sink volume clamped to <= 100%.
        assert_eq!(
            select_restore_volume_percent(Some(70), Some(46), true),
            Some(70)
        );
        assert_eq!(
            select_restore_volume_percent(Some(125), Some(46), true),
            Some(100)
        );
        assert_eq!(
            select_restore_volume_percent(None, Some(46), true),
            Some(46)
        );
        assert_eq!(select_restore_volume_percent(None, None, true), None);

        // Inactive `auraeq_sink` (not default): prefer saved original volume so stale 0% never overwrites hw.
        assert_eq!(
            select_restore_volume_percent(Some(0), Some(54), false),
            Some(54)
        );
        assert_eq!(
            select_restore_volume_percent(Some(0), Some(120), false),
            Some(100)
        );
        assert_eq!(
            select_restore_volume_percent(Some(65), None, false),
            Some(65)
        );
        assert_eq!(select_restore_volume_percent(None, None, false), None);
    }

    #[test]
    fn config_backup_manifest_deserializes_with_and_without_original_default_sink() {
        let backup = ConfigBackup::new("PipeWire Filter-Chain", Vec::new(), "test")
            .with_original_default_sink(Some(
                "alsa_output.pci-0000_00_1f.3.analog-stereo".to_string(),
            ))
            .with_original_sink_volume_percent(Some(46));
        let serialized = serde_json::to_string(&backup).expect("serialize should succeed");
        let roundtrip: ConfigBackup =
            serde_json::from_str(&serialized).expect("roundtrip deserialize should succeed");
        assert_eq!(roundtrip, backup);

        let legacy_json = r#"{
            "id": "pipewire-20260101T000000.000Z",
            "created_at": "2026-01-01T00:00:00Z",
            "backend": "PipeWire Filter-Chain",
            "files": [],
            "notes": "legacy"
        }"#;
        let legacy: ConfigBackup =
            serde_json::from_str(legacy_json).expect("legacy manifest should deserialize");
        assert!(legacy.original_default_sink.is_none());
        assert!(legacy.original_sink_volume_percent.is_none());
    }

    #[test]
    fn list_persisted_backups_returns_newest_first_and_skips_corrupt_manifests() {
        let tmp = TempDir::new().expect("tempdir");
        let config_dir = tmp.path().join("pipewire.conf.d");
        let backup_dir = tmp.path().join("backups");

        let mut backend = PipeWireBackend::with_paths(config_dir, backup_dir.clone(), true);
        assert!(backend.list_backups().expect("empty dir").is_empty());

        let b1 = backend.backup_system_config().expect("backup 1");
        let b2 = backend.backup_system_config().expect("backup 2");
        let b3 = backend.backup_system_config().expect("backup 3");

        // Add a corrupt manifest folder to verify resilient skipping
        let corrupt_dir = backup_dir.join("corrupt-snapshot");
        fs::create_dir_all(&corrupt_dir).unwrap();
        fs::write(corrupt_dir.join(BACKUP_MANIFEST_FILENAME), "{ not json").unwrap();

        let listed = backend.list_backups().expect("list_backups");
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].id, b3.id);
        assert_eq!(listed[1].id, b2.id);
        assert_eq!(listed[2].id, b1.id);
        assert_eq!(backend.load_latest_backup().unwrap(), Some(b3));
    }

    #[test]
    fn format_pactl_balance_volumes_uses_attenuation_only_pan_law() {
        assert_eq!(
            format_pactl_balance_volumes(0.0, true),
            ("100%".to_string(), "100%".to_string())
        );
        assert_eq!(
            format_pactl_balance_volumes(-0.5, true),
            ("100%".to_string(), "50%".to_string())
        );
        assert_eq!(
            format_pactl_balance_volumes(0.25, true),
            ("75%".to_string(), "100%".to_string())
        );
        assert_eq!(
            format_pactl_balance_volumes(1.0, true),
            ("0%".to_string(), "100%".to_string())
        );
        assert_eq!(
            format_pactl_balance_volumes(-0.8, false),
            ("100%".to_string(), "100%".to_string())
        );
        assert_eq!(
            format_pactl_balance_volumes(f32::NAN, true),
            ("100%".to_string(), "100%".to_string())
        );
    }
}
