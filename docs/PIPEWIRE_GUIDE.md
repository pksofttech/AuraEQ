# Linux PipeWire Filter-Chain Guide

AuraEQ integrates with Linux desktop audio via **PipeWire's `libpipewire-module-filter-chain`**, which runs natively inside the PipeWire audio graph without requiring PulseAudio compatibility hacks or root privileges.

## How It Works

1. AuraEQ generates a user-scoped PipeWire configuration snippet (typically under `~/.config/pipewire/pipewire.conf.d/99-auraeq.conf`).
2. The snippet creates a virtual stereo sink named `auraeq_sink` containing:
   - A preamp gain stage (`builtin` `copy` / gain or `bq_highshelf` unity stage).
   - 10 cascaded biquad nodes (`bq_lowshelf` at 31 Hz, 8× `bq_peaking` from 62 Hz to 8 kHz, and `bq_highshelf` at 16 kHz).
3. Audio routed into `auraeq_sink` is processed by PipeWire and forwarded to your chosen physical playback sink.

## Safety Guarantees

- **Backup Before Write:** Before modifying or creating any PipeWire config file, AuraEQ writes a timestamped backup in its backup directory.
- **Feedback Loop Protection:** AuraEQ refuses to target `auraeq_sink` (or any node containing `auraeq`) as the playback target.
- **Explicit Apply:** AuraEQ never touches `~/.config/pipewire/` automatically on startup.

## Useful PipeWire CLI Commands

```bash
# Inspect PipeWire & WirePlumber status
wpctl status

# List available sinks
pactl list short sinks

# Restart user PipeWire service after manual inspection (if needed)
systemctl --user restart pipewire wireplumber
```
