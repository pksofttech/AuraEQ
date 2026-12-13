use aura_audio_core::{AudioDevice, AudioError, SafetyGuard};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
struct RawWindowsAudioDevice {
    #[serde(alias = "DeviceID", alias = "PNPDeviceID", alias = "Id", alias = "id")]
    device_id: Option<String>,

    #[serde(
        alias = "Name",
        alias = "FriendlyName",
        alias = "ProductName",
        alias = "Caption",
        alias = "name"
    )]
    name: Option<String>,

    #[serde(alias = "Description", alias = "Manufacturer", alias = "description")]
    description: Option<String>,

    #[serde(alias = "IsDefault", alias = "Default", alias = "is_default")]
    is_default: Option<bool>,

    #[serde(alias = "Channels", alias = "channels")]
    channels: Option<u32>,

    #[serde(alias = "SampleRate", alias = "sample_rate")]
    sample_rate: Option<u32>,
}

impl RawWindowsAudioDevice {
    fn into_audio_device(self) -> Result<AudioDevice, AudioError> {
        let id_clean = self
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let name_clean = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let desc_clean = self
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let (id, name) = match (id_clean, name_clean) {
            (Some(id), Some(name)) => (id, name),
            (Some(id), None) => (id.clone(), id),
            (None, Some(name)) => (name.clone(), name),
            (None, None) => {
                return Err(AudioError::ConfigError(
                    "Windows audio device JSON entry is missing both DeviceID and Name".to_string(),
                ));
            }
        };

        let description = desc_clean.unwrap_or_else(|| name.clone());
        let is_aura_virtual_sink = SafetyGuard::is_aura_virtual_node(&id)
            || SafetyGuard::is_aura_virtual_node(&name)
            || SafetyGuard::is_aura_virtual_node(&description);

        let mut device = AudioDevice::new(id, name, description);
        device.is_default = self.is_default.unwrap_or(false);
        device.channels = self.channels.filter(|&c| c > 0).unwrap_or(2);
        device.sample_rate = self.sample_rate.filter(|&sr| sr > 0).unwrap_or(48_000);
        device.is_aura_virtual_sink = is_aura_virtual_sink;
        Ok(device)
    }
}

/// Parses JSON output from PowerShell `Get-CimInstance Win32_SoundDevice` or a WASAPI device
/// query (supporting both a JSON array and a single JSON object) into [`AudioDevice`] entries.
pub fn parse_windows_audio_devices_json(raw_json: &str) -> Result<Vec<AudioDevice>, AudioError> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return Ok(Vec::new());
    }

    let value: Value = serde_json::from_str(trimmed).map_err(|err| {
        AudioError::ConfigError(format!("failed to parse Windows audio device JSON: {err}"))
    })?;

    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => {
            let mut devices = Vec::with_capacity(items.len());
            for item in items {
                let raw: RawWindowsAudioDevice = serde_json::from_value(item).map_err(|err| {
                    AudioError::ConfigError(format!(
                        "invalid Windows audio device object in JSON array: {err}"
                    ))
                })?;
                devices.push(raw.into_audio_device()?);
            }
            Ok(devices)
        }
        Value::Object(_) => {
            let raw: RawWindowsAudioDevice = serde_json::from_value(value).map_err(|err| {
                AudioError::ConfigError(format!("invalid Windows audio device JSON object: {err}"))
            })?;
            Ok(vec![raw.into_audio_device()?])
        }
        _ => Err(AudioError::ConfigError(
            "expected a JSON object or array for Windows audio devices".to_string(),
        )),
    }
}

/// Queries active Windows playback/sound devices via read-only PowerShell `Get-CimInstance`.
#[cfg(target_os = "windows")]
pub fn discover_windows_devices() -> Result<Vec<AudioDevice>, AudioError> {
    use std::process::Command;

    const QUERY: &str = "Get-CimInstance Win32_SoundDevice | \
        Where-Object { $_.Status -eq 'OK' -or [string]::IsNullOrEmpty($_.Status) } | \
        Select-Object DeviceID, Name, Description | \
        ConvertTo-Json -Depth 2";

    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", QUERY])
        .output()
        .map_err(|err| {
            AudioError::CommandFailed(format!(
                "failed to execute PowerShell Win32_SoundDevice query: {err}"
            ))
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AudioError::CommandFailed(format!(
            "PowerShell Win32_SoundDevice query exited with {}: {}",
            output.status,
            stderr.trim()
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_windows_audio_devices_json(&stdout)
}

/// Returns [`AudioError::BackendUnavailable`] on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub fn discover_windows_devices() -> Result<Vec<AudioDevice>, AudioError> {
    Err(AudioError::BackendUnavailable(
        "Equalizer APO backend is only available on Windows".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_device_json_array_and_marks_virtual_sink() {
        let raw = r#"[
            {
                "DeviceID": "HDAUDIO\\FUNC_01&VEN_10EC&DEV_0892",
                "Name": "Speakers (Realtek High Definition Audio)",
                "Description": "Realtek High Definition Audio",
                "IsDefault": true,
                "Channels": 2,
                "SampleRate": 48000
            },
            {
                "DeviceID": "USB\\VID_1234&PID_5678",
                "Name": "Headphones (USB DAC)",
                "Description": "USB Audio 2.0 DAC",
                "Channels": 2,
                "SampleRate": 96000
            },
            {
                "DeviceID": "VIRTUAL\\AURAEQ_SINK",
                "Name": "AuraEQ Virtual Sink",
                "Description": "AuraEQ Loopback"
            }
        ]"#;

        let devices =
            parse_windows_audio_devices_json(raw).expect("array JSON should parse cleanly");
        assert_eq!(devices.len(), 3);

        assert_eq!(devices[0].id, r"HDAUDIO\FUNC_01&VEN_10EC&DEV_0892");
        assert_eq!(devices[0].name, "Speakers (Realtek High Definition Audio)");
        assert_eq!(devices[0].description, "Realtek High Definition Audio");
        assert!(devices[0].is_default);
        assert!(!devices[0].is_aura_virtual_sink);

        assert_eq!(devices[1].name, "Headphones (USB DAC)");
        assert_eq!(devices[1].sample_rate, 96_000);
        assert!(!devices[1].is_default);
        assert!(!devices[1].is_aura_virtual_sink);

        assert!(devices[2].is_aura_virtual_sink);
    }

    #[test]
    fn parses_single_windows_device_json_object() {
        let raw = r#"{
            "DeviceID": "HDAUDIO\\FUNC_01&VEN_10DE",
            "Name": "NVIDIA High Definition Audio",
            "Description": "HDMI Audio Output"
        }"#;

        let devices =
            parse_windows_audio_devices_json(raw).expect("single object JSON should parse");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id, r"HDAUDIO\FUNC_01&VEN_10DE");
        assert_eq!(devices[0].name, "NVIDIA High Definition Audio");
        assert_eq!(devices[0].description, "HDMI Audio Output");
        assert_eq!(devices[0].channels, 2);
        assert_eq!(devices[0].sample_rate, 48_000);
        assert!(!devices[0].is_aura_virtual_sink);
    }

    #[test]
    fn handles_empty_and_rejects_invalid_json() {
        assert!(
            parse_windows_audio_devices_json("   ")
                .expect("blank output should yield empty vec")
                .is_empty()
        );
        assert!(
            parse_windows_audio_devices_json("null")
                .expect("null output should yield empty vec")
                .is_empty()
        );

        let err = parse_windows_audio_devices_json("{not valid json")
            .expect_err("malformed JSON must error");
        assert!(matches!(err, AudioError::ConfigError(_)));

        let err = parse_windows_audio_devices_json(r#"{"Status": "OK"}"#)
            .expect_err("object missing DeviceID and Name must error");
        assert!(matches!(err, AudioError::ConfigError(_)));
    }
}
