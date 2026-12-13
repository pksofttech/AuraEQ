# AuraEQ Roadmap

## v0.1 — MVP Desktop + Core DSP + Safe OS Backends (Completed)
- [x] Workspace architecture, strict zero-`unsafe` policy, and documentation.
- [x] `aura-dsp`: 10-band RBJ biquad equalizer, soft limiter, frequency response curve, 2048-point `rustfft` spectrum analyzer, and DSP test signal generator.
- [x] `aura-audio-core`: `AudioBackend` trait, `SafetyGuard` (feedback loop protection + sanitization), and backup structures.
- [x] `aura-presets`: 15 built-in presets + user preset persistence with JSON & TOML import/export.
- [x] `aura-settings`: Atomic persistent settings store with corrupt-file fallback and EN/TH language preference.
- [x] `aura-backend-linux`: PipeWire filter-chain config generation, backup/restore, and device listing.
- [x] `aura-backend-windows`: Equalizer APO config generation, backup/restore, and device listing.
- [x] `aura-gui` & `aura-app`: Multi-theme (`Dark Studio`, `Studio Light`, `Midnight`, `Analog Warm`, `System`) 1100×680 `egui 0.38` interface with Thai/English localization.

## v0.2 — Studio Parametric EQ, AutoEQ, Live PipeWire Control & Per-Device Profiles (Current)
- [x] Real-time PipeWire parameter updates via `pw-cli` and managed live `pipewire -c` filter-chain runner with spike-free volume handoff.
- [x] Live loopback monitor tap (`parec`) feeding `SpectrumAnalyzer` and independent stereo Peak + RMS metering.
- [x] Full parametric per-band frequency, filter type (`LowShelf`, `Peaking`, `HighShelf`, `HighPass`, `LowPass`, `Notch`), and Q-factor editing plus dedicated HPF/LPF strip and A/B comparison slots.
- [x] AutoEQ / Equalizer APO `.txt`, JSON, and TOML import/export modal + preset search & category filters.
- [x] Per-device profile pinning & auto-switching when output devices change.
- [x] Bounded 64-step drag-coalesced Undo/Redo history & global studio keyboard shortcuts.
- [x] Interactive graph zoom (`±15 dB` / `±6 dB`), spectrum peak-hold trace, hover crosshair with musical note readout (`A4`), stereo balance control, and persistent Backup Manager modal.

## v0.3 — System Tray, Native Packaging & Platform Polish
- [ ] Interactive desktop visual QA across Linux (Wayland/X11) and Windows HiDPI displays.
- [ ] System tray quick-toggle (Bypass, Preset switch, Open Window) for Linux and Windows.
- [ ] Automated `.deb`, `.AppImage`, Flatpak manifest, and Windows MSI/NSIS installer builds.
- [ ] Optional per-channel independent Left/Right parametric EQ curves and WASAPI loopback monitor tap on Windows.
