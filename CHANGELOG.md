# Changelog

All notable changes to **AuraEQ** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-13

### Added
- **AutoEQ / Equalizer APO Import & Export (`aura-presets`, `aura-gui`):** Added `parse_autoeq_txt`, `export_autoeq_txt`, `PresetManager::import_auto_format`, and a tabbed Import/Export Preset modal supporting AutoEQ parametric `Filter N:`, `GraphicEQ:` log-frequency interpolation, AuraEQ JSON, and TOML.
- **Preset Search & Category Filtering:** Upgraded the preset selector dropdown with live search and category pills (`All`, `Reference`, `Music`, `Voice`, `Gaming`, `Custom`).
- **Per-Device Output Profiles (`aura-settings`, `aura-gui`):** Pin any saved preset to a physical audio output device and auto-switch EQ curves when switching devices.
- **Undo / Redo & Global Studio Shortcuts (`aura-gui`):** Added bounded 64-step drag-coalesced `EqHistory` with toolbar `↶`/`↷` buttons and keyboard shortcuts (`Ctrl+Z`, `Ctrl+Y`/`Ctrl+Shift+Z`, `Ctrl+S`, `Ctrl+I`, `Space`, `A`/`B`, `1–0`, `Up`/`Down` with `Shift` fine step).
- **Graph Precision Zoom, Spectrum Peak-Hold & Hover Crosshair (`aura-dsp`, `aura-gui`):** Added `±15 dB` / `±6 dB` graph scaling, allocation-free FFT spectrum peak-hold trace, White Noise test signal generator option, and interactive hover crosshair displaying frequency, musical note (`A4`), and EQ magnitude.
- **Stereo Balance & Dual Peak+RMS Metering (`aura-dsp`, `aura-backend-linux`, `aura-backend-windows`, `aura-gui`):** Added attenuation-only stereo L/R balance across DSP, PipeWire (`pactl`), and Equalizer APO (`Channel: L/R`) plus overlaid RMS + translucent Peak stereo meters with dBFS hover readouts.
- **Persistent Backup Discovery & Backup Manager (`aura-audio-core`, `aura-backend-linux`, `aura-backend-windows`, `aura-gui`):** Added `AudioBackend::list_backups()`, startup backup discovery across app restarts, and a clickable footer Backup Manager modal to inspect and restore any persisted snapshot.
- **Master Tone Layer (`Bass`, `Treble`, `Tilt EQ`) (`aura-dsp`, `aura-presets`, `aura-settings`, `aura-backend-linux`, `aura-backend-windows`, `aura-gui`):** Added a non-destructive Master Tone shelf layer (105 Hz Bass ±12 dB, 6 kHz Treble ±12 dB, and 1 kHz pivot Mastering Tilt ±6 dB) stacked after the 10-band EQ with graph contour overlay, compact single-row GUI strip, preset-lock toggle (`lock_master_tone`), AutoEQ/PipeWire/Equalizer APO export, and full Undo/Redo support.
- **Frequency Response & Spectrum Visual Redesign (`aura-settings`, `aura-gui`):** Upgraded the graph card with 4 selectable spectrum styles (`SmoothGradient`, `RtaBars`, `LedMatrix`, `MinimalLine`), visual RTA slope calibration (`0` / `3` / `4.5 dB/oct` pivoting at `1 kHz`), persisted FFT smoothing (`Fast` / `Normal` / `Smooth` + fine slider), per-vertex vertical gradient EQ & spectrum fills, toggleable `SUB–AIR` frequency zone strip, live floating drag callout pill, and a single-row header with a Graph Style & RTA Options popover.

## [0.1.1] - 2026-12-12

### Added
- Multi-theme studio styling (`Dark Studio`, `Studio Light`, `Midnight Console`, `Analog Warm`, and `System`) with full layout/contrast verification.
- Modern Digital Mixer parametric view (`LS`, `PK`, `HS`, `HPF`, `LPF`, `Notch`), rotary knobs (`Freq`, `Gain`, `Q`), dedicated HPF/LPF strip, A/B comparison slots, and 15 built-in presets.
- Live PipeWire filter-chain runner (`pipewire -c`), automatic playback stream routing, spike-free volume handoff, `pw-cli` chunked live updates, and `parec` live audio monitor tap.

## [0.1.0] - 2026-12-12

### Added
- Initial Rust Edition 2024 multi-crate workspace with workspace-wide `unsafe_code = "forbid"`.
- `aura-dsp`: 10-band RBJ biquad graphic equalizer (`31 Hz – 16 kHz`, `±15 dB`), soft-knee anti-clipping limiter, exact frequency response evaluator, 2048-point `rustfft` 64-band spectrum analyzer, and DSP test signal generator.
- `aura-audio-core`: Platform-agnostic `AudioBackend` trait, `AudioDevice`, `ConfigBackup`, `AudioError`, and `SafetyGuard` feedback-loop protection.
- `aura-presets`: 10 built-in audio presets (`Flat`, `Bass Boost`, `Vocal Clarity`, `Rock`, `Electronic`, `Jazz`, `Classical`, `Acoustic`, `Gaming`, `Late Night`) plus user preset management with JSON and TOML import/export.
- `aura-settings`: Atomic persistent settings store with English/Thai language preferences and safe defaults (`auto_apply_to_system = false`).
- Project documentation, SVG logo, Linux/Windows guides, validation scripts, and packaging skeletons.
