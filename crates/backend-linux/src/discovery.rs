//! Read-only PipeWire audio device discovery and JSON/CLI parsers.

use aura_audio_core::{AudioDevice, AudioError, SafetyGuard};
use serde_json::Value;

#[cfg(target_os = "linux")]
use std::process::Command;

/// Extracts a `u32` from a PipeWire property that may be serialized as an integer or string.
fn prop_as_u32(props: &Value, key: &str) -> Option<u32> {
    let val = props.get(key)?;
    if let Some(n) = val.as_u64() {
        return u32::try_from(n).ok();
    }
    if let Some(s) = val.as_str() {
        return s.trim().parse::<u32>().ok();
    }
    None
}

/// Extracts the `"name"` field from a PipeWire metadata entry value, whether represented as
/// a JSON object (`{"name": "..."}`) or an embedded JSON string (`"{\"name\": \"...\"}"`).
fn extract_metadata_sink_name(value: &Value) -> Option<String> {
    if let Some(name) = value.get("name").and_then(Value::as_str) {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(raw_str) = value.as_str()
        && let Ok(parsed) = serde_json::from_str::<Value>(raw_str)
        && let Some(name) = parsed.get("name").and_then(Value::as_str)
    {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Finds the default audio sink name from PipeWire's `"default"` metadata object.
fn find_default_sink_name(items: &[Value]) -> Option<String> {
    let mut configured_fallback: Option<String> = None;

    for obj in items {
        let is_metadata = obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t == "PipeWire:Interface:Metadata");
        if !is_metadata {
            continue;
        }

        let is_default_meta = obj
            .get("props")
            .and_then(|p| p.get("metadata.name"))
            .and_then(Value::as_str)
            .is_some_and(|n| n == "default");
        if !is_default_meta {
            continue;
        }

        let Some(entries) = obj.get("metadata").and_then(Value::as_array) else {
            continue;
        };

        for entry in entries {
            let Some(key) = entry.get("key").and_then(Value::as_str) else {
                continue;
            };
            let Some(val) = entry.get("value") else {
                continue;
            };
            if key == "default.audio.sink"
                && let Some(name) = extract_metadata_sink_name(val)
            {
                return Some(name);
            }
            if key == "default.configured.audio.sink"
                && configured_fallback.is_none()
                && let Some(name) = extract_metadata_sink_name(val)
            {
                configured_fallback = Some(name);
            }
        }
    }

    configured_fallback
}

/// Sorts discovered devices with default sinks first, then alphabetically by description.
fn sort_devices(devices: &mut [AudioDevice]) {
    devices.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| {
                a.description
                    .to_ascii_lowercase()
                    .cmp(&b.description.to_ascii_lowercase())
            })
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Parses the JSON output of `pw-dump` into a sorted list of PipeWire `Audio/Sink` devices.
pub fn parse_pw_dump_json(raw_json: &str) -> Result<Vec<AudioDevice>, AudioError> {
    let parsed: Value = serde_json::from_str(raw_json).map_err(|err| {
        AudioError::ConfigError(format!("failed to parse pw-dump JSON output: {err}"))
    })?;

    let Some(items) = parsed.as_array() else {
        return Err(AudioError::ConfigError(
            "pw-dump JSON root must be an array".to_string(),
        ));
    };

    let default_sink = find_default_sink_name(items);
    let mut devices = Vec::new();

    for obj in items {
        let Some(props) = obj.get("info").and_then(|i| i.get("props")) else {
            continue;
        };

        let is_audio_sink = props
            .get("media.class")
            .and_then(Value::as_str)
            .is_some_and(|mc| mc == "Audio/Sink");
        if !is_audio_sink {
            continue;
        }

        let Some(node_name) = props
            .get("node.name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        let description = props
            .get("node.description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                props
                    .get("node.nick")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or(node_name);

        let channels = prop_as_u32(props, "audio.channels")
            .filter(|&c| c > 0)
            .unwrap_or(2);
        let sample_rate = prop_as_u32(props, "audio.rate")
            .filter(|&r| r > 0)
            .unwrap_or(48_000);

        let is_default = default_sink.as_deref() == Some(node_name);
        let is_aura_virtual_sink = SafetyGuard::is_aura_virtual_node(node_name)
            || SafetyGuard::is_aura_virtual_node(description);

        devices.push(AudioDevice {
            id: node_name.to_string(),
            name: node_name.to_string(),
            description: description.to_string(),
            is_default,
            channels,
            sample_rate,
            is_aura_virtual_sink,
        });
    }

    sort_devices(&mut devices);
    Ok(devices)
}

/// Locates the numeric PipeWire object ID of a node with the given `node.name` in `pw-dump` JSON.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn find_node_id_by_name(raw_json: &str, target_node_name: &str) -> Option<u64> {
    let parsed: Value = serde_json::from_str(raw_json).ok()?;
    let items = parsed.as_array()?;

    for obj in items {
        let Some(props) = obj.get("info").and_then(|i| i.get("props")) else {
            continue;
        };
        let matches_name = props
            .get("node.name")
            .and_then(Value::as_str)
            .is_some_and(|n| n == target_node_name);
        if matches_name && let Some(id) = obj.get("id").and_then(Value::as_u64) {
            return Some(id);
        }
    }

    None
}

/// Parses `pactl list short sinks` output as a fallback device discovery source.
#[must_use]
pub fn parse_pactl_short_sinks(output: &str, default_sink: Option<&str>) -> Vec<AudioDevice> {
    let default_trimmed = default_sink.map(str::trim).filter(|s| !s.is_empty());
    let mut devices = Vec::new();

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let columns: Vec<&str> = if trimmed.contains('\t') {
            trimmed.split('\t').collect()
        } else {
            trimmed.split_whitespace().collect()
        };

        if columns.len() < 2 {
            continue;
        }

        let sink_name = columns[1].trim();
        if sink_name.is_empty() {
            continue;
        }

        let mut channels = 2_u32;
        let mut sample_rate = 48_000_u32;

        // Parse sample spec tokens such as "s32le 2ch 48000Hz"
        let spec_iter = columns
            .iter()
            .skip(2)
            .flat_map(|col| col.split_whitespace());
        for token in spec_iter {
            if let Some(ch_str) = token.strip_suffix("ch")
                && let Ok(ch) = ch_str.parse::<u32>()
                && ch > 0
            {
                channels = ch;
            } else if let Some(hz_str) = token.strip_suffix("Hz")
                && let Ok(hz) = hz_str.parse::<u32>()
                && hz > 0
            {
                sample_rate = hz;
            }
        }

        let is_default = default_trimmed == Some(sink_name);
        let is_aura_virtual_sink = SafetyGuard::is_aura_virtual_node(sink_name);

        devices.push(AudioDevice {
            id: sink_name.to_string(),
            name: sink_name.to_string(),
            description: sink_name.to_string(),
            is_default,
            channels,
            sample_rate,
            is_aura_virtual_sink,
        });
    }

    sort_devices(&mut devices);
    devices
}

/// Represents an active playback stream (`Sink Input`) discovered from `pactl list sink-inputs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkInputInfo {
    pub id: u32,
    pub sink_id: u32,
    pub driver: String,
    pub app_name: String,
    pub node_name: String,
    pub process_id: Option<u32>,
}

/// Strips matching surrounding double quotes and unescapes `\"` / `\\` in `pactl` property values.
fn unquote_pactl_value(raw: &str) -> String {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    inner.replace("\\\"", "\"").replace("\\\\", "\\")
}

/// Parses the verbose output of `pactl list sink-inputs` into structured `SinkInputInfo` records.
#[must_use]
pub fn parse_pactl_sink_inputs(output: &str) -> Vec<SinkInputInfo> {
    let mut results = Vec::new();
    let mut current: Option<SinkInputInfo> = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("Sink Input #") {
            if let Some(prev) = current.take() {
                results.push(prev);
            }
            if let Ok(id) = rest.trim().parse::<u32>() {
                current = Some(SinkInputInfo {
                    id,
                    sink_id: 0,
                    driver: String::new(),
                    app_name: String::new(),
                    node_name: String::new(),
                    process_id: None,
                });
            }
            continue;
        }

        let Some(entry) = current.as_mut() else {
            continue;
        };

        if let Some(val) = trimmed.strip_prefix("Sink:") {
            if let Ok(sink_id) = val.trim().parse::<u32>() {
                entry.sink_id = sink_id;
            }
        } else if let Some(val) = trimmed.strip_prefix("Driver:") {
            entry.driver = val.trim().to_string();
        } else if let Some((raw_key, raw_val)) = trimmed.split_once('=') {
            let key = raw_key.trim();
            let val = unquote_pactl_value(raw_val);
            match key {
                "application.name" => entry.app_name = val,
                "node.name" => entry.node_name = val,
                "application.process.id" => {
                    entry.process_id = val.trim().parse::<u32>().ok();
                }
                _ => {}
            }
        }
    }

    if let Some(last) = current {
        results.push(last);
    }

    results
}

/// Returns sink-input stream IDs that are safe to route into `auraeq_sink` (or back to hardware),
/// strictly excluding AuraEQ's own `pipewire -c` runner PID and any AuraEQ virtual playback node
/// to prevent audio feedback loops.
#[must_use]
pub fn filter_routable_sink_inputs(inputs: &[SinkInputInfo], exclude_pid: Option<u32>) -> Vec<u32> {
    inputs
        .iter()
        .filter(|input| {
            if let (Some(excl), Some(pid)) = (exclude_pid, input.process_id)
                && pid == excl
            {
                return false;
            }

            let node_lower = input.node_name.to_ascii_lowercase();
            let app_lower = input.app_name.to_ascii_lowercase();

            if SafetyGuard::is_aura_virtual_node(&input.node_name)
                || SafetyGuard::is_aura_virtual_node(&input.app_name)
                || node_lower.contains("auraeq")
                || app_lower.contains("auraeq")
            {
                return false;
            }

            true
        })
        .map(|input| input.id)
        .collect()
}

/// Discovers PipeWire audio output sinks in read-only mode.
#[cfg(target_os = "linux")]
pub fn discover_pipewire_devices() -> Result<Vec<AudioDevice>, AudioError> {
    match Command::new("pw-dump").output() {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            match parse_pw_dump_json(&stdout) {
                Ok(devices) => return Ok(devices),
                Err(err) => {
                    tracing::warn!("pw-dump parse failed ({err}); falling back to pactl");
                }
            }
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            tracing::warn!(
                "pw-dump exited with {}: {}; falling back to pactl",
                output.status,
                stderr.trim()
            );
        }
        Err(err) => {
            tracing::debug!("pw-dump could not be executed ({err}); falling back to pactl");
        }
    }

    let sinks_output = Command::new("pactl")
        .args(["list", "short", "sinks"])
        .output()
        .map_err(|err| {
            AudioError::BackendUnavailable(format!(
                "neither pw-dump nor pactl could be executed: {err}"
            ))
        })?;

    if !sinks_output.status.success() {
        let stderr = String::from_utf8_lossy(&sinks_output.stderr);
        return Err(AudioError::CommandFailed(format!(
            "pactl list short sinks failed: {}",
            stderr.trim()
        )));
    }

    let default_sink = Command::new("pactl")
        .arg("get-default-sink")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let stdout = String::from_utf8_lossy(&sinks_output.stdout);
    Ok(parse_pactl_short_sinks(&stdout, default_sink.as_deref()))
}

/// Discovers PipeWire audio output sinks (unavailable on non-Linux targets).
#[cfg(not(target_os = "linux"))]
pub fn discover_pipewire_devices() -> Result<Vec<AudioDevice>, AudioError> {
    Err(AudioError::BackendUnavailable(
        "PipeWire is only available on Linux".to_string(),
    ))
}

/// Performs a read-only check for whether PipeWire tools and a running PipeWire daemon are available.
#[cfg(target_os = "linux")]
#[must_use]
pub fn is_pipewire_available() -> bool {
    if let Ok(output) = Command::new("pw-cli").args(["info", "0"]).output()
        && output.status.success()
    {
        return true;
    }

    if let Ok(output) = Command::new("pw-dump").output()
        && output.status.success()
        && !output.stdout.is_empty()
    {
        return true;
    }

    if let Ok(output) = Command::new("pactl").arg("info").output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        return stdout.to_ascii_lowercase().contains("pipewire");
    }

    false
}

/// Always returns `false` on non-Linux targets.
#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn is_pipewire_available() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PW_DUMP: &str = r#"[
      {
        "id": 0,
        "type": "PipeWire:Interface:Core",
        "info": {
          "version": "1.0.5",
          "name": "pipewire-0"
        }
      },
      {
        "id": 36,
        "type": "PipeWire:Interface:Metadata",
        "props": {
          "metadata.name": "default"
        },
        "metadata": [
          {
            "subject": 0,
            "key": "default.audio.sink",
            "type": "Spa:String:JSON",
            "value": { "name": "alsa_output.pci-0000_00_1f.3.analog-stereo" }
          },
          {
            "subject": 0,
            "key": "default.audio.source",
            "type": "Spa:String:JSON",
            "value": { "name": "alsa_input.pci-0000_00_1f.3.analog-stereo" }
          }
        ]
      },
      {
        "id": 50,
        "type": "PipeWire:Interface:Node",
        "info": {
          "props": {
            "media.class": "Audio/Sink",
            "node.name": "bluez_output.AA_BB_CC.a2dp-sink",
            "node.description": "Sony WH-1000XM5",
            "audio.channels": 2,
            "audio.rate": 44100
          }
        }
      },
      {
        "id": 51,
        "type": "PipeWire:Interface:Node",
        "info": {
          "props": {
            "media.class": "Audio/Sink",
            "node.name": "alsa_output.pci-0000_00_1f.3.analog-stereo",
            "node.description": "Built-in Audio Analog Stereo",
            "audio.channels": 2,
            "audio.rate": 48000
          }
        }
      },
      {
        "id": 52,
        "type": "PipeWire:Interface:Node",
        "info": {
          "props": {
            "media.class": "Audio/Sink",
            "node.name": "auraeq_sink",
            "node.description": "AuraEQ 10-Band Equalizer",
            "audio.channels": 2
          }
        }
      },
      {
        "id": 53,
        "type": "PipeWire:Interface:Node",
        "info": {
          "props": {
            "media.class": "Audio/Source",
            "node.name": "alsa_input.pci-0000_00_1f.3.analog-stereo",
            "node.description": "Built-in Microphone"
          }
        }
      },
      {
        "id": 54,
        "type": "PipeWire:Interface:Node",
        "info": {
          "props": {
            "media.class": "Audio/Sink",
            "node.name": "alsa_output.usb-dac.analog-stereo",
            "node.nick": "USB DAC Fallback Nick",
            "audio.channels": "6",
            "audio.rate": "96000"
          }
        }
      }
    ]"#;

    #[test]
    fn parses_realistic_pw_dump_json_and_sorts_default_first() {
        let devices = parse_pw_dump_json(SAMPLE_PW_DUMP).expect("valid pw-dump JSON should parse");

        // Audio/Source must be excluded; 4 Audio/Sink nodes remain
        assert_eq!(devices.len(), 4);

        // Default sink must come first
        assert_eq!(devices[0].id, "alsa_output.pci-0000_00_1f.3.analog-stereo");
        assert!(devices[0].is_default);
        assert!(!devices[0].is_aura_virtual_sink);
        assert_eq!(devices[0].channels, 2);
        assert_eq!(devices[0].sample_rate, 48_000);

        // Remaining sorted alphabetically by description:
        // "AuraEQ 10-Band Equalizer", "Sony WH-1000XM5", "USB DAC Fallback Nick"
        assert_eq!(devices[1].id, "auraeq_sink");
        assert!(!devices[1].is_default);
        assert!(devices[1].is_aura_virtual_sink);
        assert_eq!(devices[1].sample_rate, 48_000);

        assert_eq!(devices[2].id, "bluez_output.AA_BB_CC.a2dp-sink");
        assert_eq!(devices[2].description, "Sony WH-1000XM5");
        assert_eq!(devices[2].sample_rate, 44_100);
        assert!(!devices[2].is_aura_virtual_sink);

        assert_eq!(devices[3].id, "alsa_output.usb-dac.analog-stereo");
        assert_eq!(devices[3].description, "USB DAC Fallback Nick");
        assert_eq!(devices[3].channels, 6);
        assert_eq!(devices[3].sample_rate, 96_000);

        assert_eq!(
            find_node_id_by_name(SAMPLE_PW_DUMP, "auraeq_sink"),
            Some(52)
        );
        assert_eq!(find_node_id_by_name(SAMPLE_PW_DUMP, "nonexistent"), None);
    }

    #[test]
    fn parses_pactl_short_sinks_correctly() {
        let output = "\
51\talsa_output.pci-0000_00_1f.3.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tRUNNING
52\tbluez_output.11_22_33.a2dp-sink\tPipeWire\tfloat32le 2ch 44100Hz\tIDLE
53\tauraeq_sink\tPipeWire\tfloat32le 2ch 48000Hz\tSUSPENDED
";
        let devices = parse_pactl_short_sinks(output, Some("bluez_output.11_22_33.a2dp-sink"));

        assert_eq!(devices.len(), 3);
        // Default sink first
        assert_eq!(devices[0].id, "bluez_output.11_22_33.a2dp-sink");
        assert!(devices[0].is_default);
        assert_eq!(devices[0].sample_rate, 44_100);
        assert_eq!(devices[0].channels, 2);

        // Alphabetical remainder: alsa_output..., auraeq_sink
        assert_eq!(devices[1].id, "alsa_output.pci-0000_00_1f.3.analog-stereo");
        assert!(!devices[1].is_default);
        assert!(!devices[1].is_aura_virtual_sink);
        assert_eq!(devices[1].sample_rate, 48_000);

        assert_eq!(devices[2].id, "auraeq_sink");
        assert!(devices[2].is_aura_virtual_sink);
    }

    #[test]
    fn rejects_malformed_pw_dump_json() {
        assert!(parse_pw_dump_json("not json").is_err());
        assert!(parse_pw_dump_json("{}").is_err());
    }

    #[test]
    fn parses_pactl_sink_inputs_and_filters_out_auraeq_and_runner_pid() {
        let sample = "\
Sink Input #71
\tDriver: PipeWire
\tOwner Module: n/a
\tClient: 58
\tSink: 51
\tProperties:
\t\tapplication.name = \"Chromium\"
\t\tapplication.process.id = \"4242\"
\t\tnode.name = \"Chromium\"
\t\tmedia.name = \"YouTube - Synthwave Mix\"

Sink Input #72
\tDriver: PipeWire
\tOwner Module: n/a
\tClient: 60
\tSink: 51
\tProperties:
\t\tapplication.name = \"PipeWire\"
\t\tapplication.process.id = \"9001\"
\t\tnode.name = \"auraeq_output\"

Sink Input #73
\tDriver: PipeWire
\tOwner Module: n/a
\tClient: 61
\tSink: 51
\tProperties:
\t\tapplication.name = \"pipewire\"
\t\tapplication.process.id = \"9999\"
\t\tnode.name = \"playback_internal_stream\"

Sink Input #74
\tDriver: PipeWire
\tOwner Module: n/a
\tClient: 62
\tSink: 51
\tProperties:
\t\tapplication.name = \"Firefox\"
\t\tapplication.process.id = \"5555\"
\t\tnode.name = \"Firefox\"

Sink Input #75
\tDriver: PipeWire
\tOwner Module: n/a
\tClient: 63
\tSink: 51
\tProperties:
\t\tapplication.name = \"AuraEQ Helper\"
\t\tapplication.process.id = \"7777\"
\t\tnode.name = \"custom_node\"
";

        let parsed = parse_pactl_sink_inputs(sample);
        assert_eq!(parsed.len(), 5);

        assert_eq!(parsed[0].id, 71);
        assert_eq!(parsed[0].sink_id, 51);
        assert_eq!(parsed[0].driver, "PipeWire");
        assert_eq!(parsed[0].app_name, "Chromium");
        assert_eq!(parsed[0].node_name, "Chromium");
        assert_eq!(parsed[0].process_id, Some(4242));

        assert_eq!(parsed[1].id, 72);
        assert_eq!(parsed[1].node_name, "auraeq_output");
        assert_eq!(parsed[1].process_id, Some(9001));

        // Exclude runner PID 9999:
        // - #71 (Chromium/YouTube) MUST be routed
        // - #72 (auraeq_output) MUST be excluded
        // - #73 (runner PID 9999) MUST be excluded
        // - #74 (Firefox) MUST be routed
        // - #75 (AuraEQ app_name) MUST be excluded
        let routable = filter_routable_sink_inputs(&parsed, Some(9999));
        assert_eq!(routable, vec![71, 74]);
    }
}
