# AuraEQ Roadmap

## v0.1 — MVP Desktop + Core DSP + Safe OS Backends (Current)
- [x] Workspace architecture, strict zero-`unsafe` policy, and documentation.
- [x] `aura-dsp`: 10-band RBJ biquad equalizer, soft limiter, frequency response curve, 2048-point `rustfft` spectrum analyzer, and DSP test signal generator.
- [x] `aura-audio-core`: `AudioBackend` trait, `SafetyGuard` (feedback loop protection + sanitization), and backup structures.
- [x] `aura-presets`: 10 built-in presets + user preset persistence with JSON & TOML import/export.
- [x] `aura-settings`: Atomic persistent settings store with corrupt-file fallback and EN/TH language preference.
- [ ] `aura-backend-linux`: PipeWire filter-chain config generation, backup/restore, and device listing.
- [ ] `aura-backend-windows`: Equalizer APO config generation, backup/restore, and device listing.
- [ ] `aura-gui` & `aura-app`: Dark studio 1100×680 `egui 0.38` interface with Thai/English localization.

## v0.2 — Live PipeWire Control & Real-Time Audio Monitor Tap
- Real-time PipeWire parameter updates via `pw-cli` / PipeWire control ports without reloading filter-chain graphs.
- Live loopback monitor tap feeding `SpectrumAnalyzer` from actual system output audio.
- Per-device profile auto-switching (e.g., Headphones vs. Speakers).

## v0.3 — Parametric EQ & AutoEQ Import
- Unlock per-band frequency, filter type (Low-Shelf, Peaking, High-Shelf, Low-Pass, High-Pass, Notch), and Q factor editing.
- Import headphone correction curves from AutoEQ / Equalizer APO `.txt` files.
- A/B comparison slots and undo/redo history stack.

## v0.4 — System Tray & Native Packaging
- System tray quick-toggle (Bypass, Preset switch, Open Window) for Linux and Windows.
- Automated `.deb`, `.AppImage`, Flatpak manifest, and Windows MSI/NSIS installer builds.
