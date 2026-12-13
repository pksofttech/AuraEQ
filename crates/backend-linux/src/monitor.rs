//! Non-blocking read-only PipeWire audio monitor tap for real-time FFT spectrum visualization.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::process::{Child, Command, Stdio};
#[cfg(target_os = "linux")]
use std::sync::mpsc::sync_channel;

use aura_audio_core::AudioError;

/// Sample rate requested from the PipeWire/Pulse monitor stream (Hz).
pub const MONITOR_SAMPLE_RATE: u32 = 48_000;

/// Channel count requested from the PipeWire/Pulse monitor stream (interleaved stereo L/R).
pub const MONITOR_CHANNELS: u32 = 2;

/// Bounded channel depth in sample chunks (never grows unbounded).
#[cfg(target_os = "linux")]
const CHANNEL_CAPACITY: usize = 16;

/// Number of stereo frames read per chunk (512 frames ≈ 10.7 ms at 48 kHz).
#[cfg(target_os = "linux")]
const CHUNK_FRAMES: usize = 512;

/// Number of bytes per `f32` sample.
const BYTES_PER_F32: usize = 4;

/// Number of bytes per interleaved stereo frame (`[L, R]` of `f32`).
const BYTES_PER_STEREO_FRAME: usize = BYTES_PER_F32 * 2;

/// Sanitizes a decoded PCM sample by replacing non-finite values with `0.0` and clamping to `[-4.0, 4.0]`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[inline]
fn sanitize_pcm_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-4.0, 4.0)
    } else {
        0.0
    }
}

/// Decodes interleaved stereo little-endian `f32` PCM bytes (`[L0, R0, L1, R1, ...]`) into `out`,
/// carrying over any trailing `1..=7` bytes in `remainder` so L/R frame alignment never slips
/// across partial reads. `out.len()` is always an exact multiple of 2.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn decode_stereo_f32_le_bytes(
    input: &[u8],
    remainder: &mut Vec<u8>,
    out: &mut Vec<f32>,
) {
    out.clear();
    if remainder.is_empty() && input.len() < BYTES_PER_STEREO_FRAME {
        remainder.extend_from_slice(input);
        return;
    }

    let mut offset = 0;

    // Complete any partial 8-byte stereo frame left over from the previous read.
    if !remainder.is_empty() {
        let needed = BYTES_PER_STEREO_FRAME - remainder.len();
        if input.len() < needed {
            remainder.extend_from_slice(input);
            return;
        }
        remainder.extend_from_slice(&input[..needed]);
        let left = f32::from_le_bytes([remainder[0], remainder[1], remainder[2], remainder[3]]);
        let right = f32::from_le_bytes([remainder[4], remainder[5], remainder[6], remainder[7]]);
        out.push(sanitize_pcm_sample(left));
        out.push(sanitize_pcm_sample(right));
        remainder.clear();
        offset = needed;
    }

    let remaining = &input[offset..];
    let (chunks, tail) = remaining.as_chunks::<BYTES_PER_STEREO_FRAME>();

    for chunk in chunks {
        let left = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let right = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        out.push(sanitize_pcm_sample(left));
        out.push(sanitize_pcm_sample(right));
    }

    if !tail.is_empty() {
        remainder.extend_from_slice(tail);
    }
}

/// Read-only live PipeWire audio monitor tap feeding a bounded channel for GUI FFT visualization.
pub struct LiveAudioMonitor {
    running: Arc<AtomicBool>,
    receiver: Mutex<Option<Receiver<Vec<f32>>>>,
    last_error: Arc<Mutex<Option<String>>>,
    #[cfg(target_os = "linux")]
    child: Arc<Mutex<Option<Child>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for LiveAudioMonitor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveAudioMonitor")
            .field("running", &self.is_running())
            .field("last_error", &self.last_error())
            .finish()
    }
}

impl Default for LiveAudioMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveAudioMonitor {
    /// Creates a new idle `LiveAudioMonitor` without spawning any subprocess.
    #[must_use]
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            receiver: Mutex::new(None),
            last_error: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "linux")]
            child: Arc::new(Mutex::new(None)),
            worker: Mutex::new(None),
        }
    }

    /// Returns `true` while the background monitor capture thread is actively running.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Returns the last error recorded by the monitor, if any.
    #[must_use]
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|guard| guard.clone())
    }

    /// Records an error message in `last_error`.
    fn set_error(&self, msg: Option<String>) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = msg;
        }
    }

    /// Non-blocking drain of all currently queued interleaved stereo (`[L0, R0, L1, R1, ...]`)
    /// audio samples into `out`.
    /// Never blocks the caller even if the monitor lock is temporarily contended.
    pub fn drain_samples(&self, out: &mut Vec<f32>) {
        let Ok(guard) = self.receiver.try_lock() else {
            return;
        };
        let Some(rx) = guard.as_ref() else {
            return;
        };
        while let Ok(chunk) = rx.try_recv() {
            out.extend_from_slice(&chunk);
        }
    }

    /// Starts the read-only PipeWire audio monitor for the given sink (or default monitor if `None`).
    #[cfg(target_os = "linux")]
    pub fn start(&self, sink_name: Option<&str>) -> Result<(), AudioError> {
        // Cleanly stop any prior session first so we never leak child processes.
        self.stop();
        self.set_error(None);

        let mut child_proc = spawn_monitor_process(sink_name).inspect_err(|err| {
            self.set_error(Some(err.to_string()));
        })?;

        let Some(mut stdout) = child_proc.stdout.take() else {
            let _ = child_proc.kill();
            let _ = child_proc.wait();
            let err = AudioError::CommandFailed(
                "audio monitor process stdout pipe was unavailable".to_string(),
            );
            self.set_error(Some(err.to_string()));
            return Err(err);
        };

        let (tx, rx) = sync_channel::<Vec<f32>>(CHANNEL_CAPACITY);

        if let Ok(mut child_guard) = self.child.lock() {
            *child_guard = Some(child_proc);
        }
        if let Ok(mut rx_guard) = self.receiver.lock() {
            *rx_guard = Some(rx);
        }

        self.running.store(true, Ordering::Release);

        let running_flag = Arc::clone(&self.running);
        let child_arc = Arc::clone(&self.child);
        let error_arc = Arc::clone(&self.last_error);

        let handle = std::thread::Builder::new()
            .name("auraeq-pw-monitor".to_string())
            .spawn(move || {
                let mut raw_buf = [0_u8; CHUNK_FRAMES * BYTES_PER_STEREO_FRAME];
                let mut remainder = Vec::with_capacity(BYTES_PER_STEREO_FRAME);
                let mut decoded = Vec::with_capacity(CHUNK_FRAMES * 2);

                while running_flag.load(Ordering::Acquire) {
                    match stdout.read(&mut raw_buf) {
                        Ok(0) => {
                            // EOF: child process terminated
                            break;
                        }
                        Ok(n) => {
                            decode_stereo_f32_le_bytes(&raw_buf[..n], &mut remainder, &mut decoded);
                            if !decoded.is_empty() {
                                // Non-blocking send: drop chunk cleanly if GUI is behind.
                                let _ = tx.try_send(decoded.clone());
                            }
                        }
                        Err(err) => {
                            if running_flag.load(Ordering::Acquire)
                                && let Ok(mut err_guard) = error_arc.lock()
                            {
                                *err_guard = Some(format!("audio monitor read error: {err}"));
                            }
                            break;
                        }
                    }
                }

                running_flag.store(false, Ordering::Release);

                // Ensure the child process is reaped if it exited on its own.
                if let Ok(mut child_guard) = child_arc.lock()
                    && let Some(mut proc) = child_guard.take()
                {
                    let _ = proc.kill();
                    let _ = proc.wait();
                }
            })
            .map_err(|err| {
                self.running.store(false, Ordering::Release);
                if let Ok(mut child_guard) = self.child.lock()
                    && let Some(mut proc) = child_guard.take()
                {
                    let _ = proc.kill();
                    let _ = proc.wait();
                }
                let audio_err = AudioError::Io(err);
                self.set_error(Some(audio_err.to_string()));
                audio_err
            })?;

        if let Ok(mut worker_guard) = self.worker.lock() {
            *worker_guard = Some(handle);
        }

        Ok(())
    }

    /// Unavailable on non-Linux platforms.
    #[cfg(not(target_os = "linux"))]
    pub fn start(&self, _sink_name: Option<&str>) -> Result<(), AudioError> {
        let err = AudioError::BackendUnavailable(
            "PipeWire live audio monitor is only available on Linux".to_string(),
        );
        self.set_error(Some(err.to_string()));
        Err(err)
    }

    /// Stops the live monitor cleanly, killing and reaping the child process so no orphans remain.
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);

        #[cfg(target_os = "linux")]
        if let Ok(mut child_guard) = self.child.lock()
            && let Some(mut proc) = child_guard.take()
        {
            let _ = proc.kill();
            let _ = proc.wait();
        }

        if let Ok(mut worker_guard) = self.worker.lock()
            && let Some(handle) = worker_guard.take()
        {
            let _ = handle.join();
        }

        if let Ok(mut rx_guard) = self.receiver.lock() {
            *rx_guard = None;
        }
    }
}

impl Drop for LiveAudioMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Formats the `parec` monitor device string from an optional sink name.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn format_parec_monitor_device(sink_name: Option<&str>) -> String {
    match sink_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) if name.ends_with(".monitor") => name.to_string(),
        Some(name) => format!("{name}.monitor"),
        None => "@DEFAULT_MONITOR@".to_string(),
    }
}

#[cfg(target_os = "linux")]
fn spawn_monitor_process(sink_name: Option<&str>) -> Result<Child, AudioError> {
    let monitor_dev = format_parec_monitor_device(sink_name);

    // Prefer `parec` (PipeWire-Pulse raw float32le stereo sink monitor) and fall back to `pw-cat`.
    let parec_attempt = Command::new("parec")
        .args([
            "--format=float32le",
            &format!("--rate={MONITOR_SAMPLE_RATE}"),
            &format!("--channels={MONITOR_CHANNELS}"),
            &format!("--device={monitor_dev}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();

    match parec_attempt {
        Ok(child) => return Ok(child),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            tracing::debug!("parec not found, falling back to pw-cat monitor");
        }
        Err(err) => {
            tracing::warn!("parec spawn failed ({err}), trying pw-cat fallback");
        }
    }

    let mut pw_cat = Command::new("pw-cat");
    pw_cat.args([
        "--record",
        "--format",
        "f32",
        "--rate",
        &MONITOR_SAMPLE_RATE.to_string(),
        "--channels",
        &MONITOR_CHANNELS.to_string(),
        "--properties",
        "stream.capture.sink=true",
    ]);

    if let Some(target) = sink_name.map(str::trim).filter(|s| !s.is_empty()) {
        let stripped = target.strip_suffix(".monitor").unwrap_or(target);
        pw_cat.args(["--target", stripped]);
    }

    pw_cat
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            AudioError::BackendUnavailable(format!(
                "failed to launch PipeWire audio monitor (tried parec and pw-cat): {err}"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_stereo_f32_le_bytes_preserves_lr_alignment_and_sanitizes() {
        // Three stereo frames: [L0, R0, L1, R1, L2, R2] = 24 bytes
        let samples = [
            0.5_f32,
            -0.25_f32,
            f32::NAN,
            10.0_f32,
            -9.5_f32,
            f32::INFINITY,
        ];
        let mut raw = Vec::new();
        for s in samples {
            raw.extend_from_slice(&s.to_le_bytes());
        }

        let mut remainder = Vec::with_capacity(BYTES_PER_STEREO_FRAME);
        let mut decoded = Vec::new();
        let mut collected = Vec::new();

        // Feed in awkward byte slices that split both samples and stereo frames:
        // 3 bytes, 2 bytes (total 5 < 8), 6 bytes (total 11 -> emits 1 frame, 3 rem), rest (13 -> emits 2 frames)
        for slice in [&raw[0..3], &raw[3..5], &raw[5..11], &raw[11..]] {
            decode_stereo_f32_le_bytes(slice, &mut remainder, &mut decoded);
            assert_eq!(
                decoded.len() % 2,
                0,
                "every decoded chunk must be an exact multiple of 2 stereo samples"
            );
            assert!(
                remainder.len() < BYTES_PER_STEREO_FRAME,
                "remainder must never reach a full stereo frame"
            );
            collected.extend_from_slice(&decoded);
        }

        assert!(remainder.is_empty());
        assert_eq!(collected.len(), 6);
        assert!((collected[0] - 0.5).abs() < 1e-6); // L0
        assert!((collected[1] + 0.25).abs() < 1e-6); // R0
        assert_eq!(collected[2], 0.0); // L1: NaN sanitized
        assert_eq!(collected[3], 4.0); // R1: clamped upper bound
        assert_eq!(collected[4], -4.0); // L2: clamped lower bound
        assert_eq!(collected[5], 0.0); // R2: Inf sanitized
    }

    #[test]
    fn format_parec_monitor_device_appends_monitor_suffix_once() {
        assert_eq!(format_parec_monitor_device(None), "@DEFAULT_MONITOR@");
        assert_eq!(format_parec_monitor_device(Some("  ")), "@DEFAULT_MONITOR@");
        assert_eq!(
            format_parec_monitor_device(Some("alsa_output.pci.analog-stereo")),
            "alsa_output.pci.analog-stereo.monitor"
        );
        assert_eq!(
            format_parec_monitor_device(Some("alsa_output.pci.analog-stereo.monitor")),
            "alsa_output.pci.analog-stereo.monitor"
        );
    }

    #[test]
    fn idle_monitor_is_safe_and_non_blocking() {
        let monitor = LiveAudioMonitor::new();
        assert!(!monitor.is_running());
        assert!(monitor.last_error().is_none());

        let mut out = Vec::new();
        monitor.drain_samples(&mut out);
        assert!(out.is_empty());

        // Stopping an idle monitor is idempotent
        monitor.stop();
        assert!(!monitor.is_running());
    }
}
