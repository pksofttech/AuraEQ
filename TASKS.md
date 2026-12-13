# AuraEQ Tasks

Status Legend:
- `[ ]` Pending
- `[~]` In Progress
- `[x]` Completed
- `[!]` Blocked

---

## Stage A — Workspace Scaffold & Core Crates
- [x] Initialize workspace `Cargo.toml` (Edition 2024, resolver 3, `unsafe_code = "forbid"`)
- [x] Create root docs & metadata (`LICENSE`, `.gitignore`, `AGENTS.md`, `PROJECT_SPEC.md`, `README.md`, `ROADMAP.md`, `TASKS.md`, `CHANGELOG.md`)
- [x] Create `assets/auraeq.svg`, `docs/`, `scripts/`, `packaging/`, and `tests/`
- [x] Implement `crates/dsp` (`aura-dsp`): params, RBJ biquads, soft limiter, 10-band equalizer, FFT spectrum analyzer, test signal generator, and unit tests
- [x] Implement `crates/audio-core` (`aura-audio-core`): error, device, backup, safety guard, `AudioBackend` trait, and unit tests
- [x] Implement `crates/presets` (`aura-presets`): 10 built-in presets, `PresetManager` with JSON/TOML import/export, and unit tests
- [x] Implement `crates/settings` (`aura-settings`): `AppSettings`, atomic `SettingsStore`, corrupt-file fallback, and unit tests
- [x] Create compiling stubs for `backend-linux`, `backend-windows`, `gui`, and `app`

## Stage B — Platform Audio Backends
- [x] Implement `crates/backend-linux` (`aura-backend-linux`): PipeWire filter-chain generator, device discovery, backup/restore, monitor hook, and unit tests
- [x] Implement `crates/backend-windows` (`aura-backend-windows`): Equalizer APO generator, device discovery, backup/restore, and unit tests

## Stage C — Desktop GUI, App Wiring & Integration Tests
- [x] Implement `crates/gui` (`aura-gui`): Dark studio theme, frequency response + spectrum canvas, 10-band sliders, preamp, presets, settings, font loading, and EN/TH i18n
- [x] Implement `crates/app` (`aura-app`): CLI/logging init, platform backend selection, and window configuration (`1100x680`)
- [x] Add end-to-end workspace integration tests in `crates/app/tests/integration_tests.rs`
- [x] Run full `./scripts/validate.sh` suite (`fmt`, `check`, `clippy`, `test`, `build --release`)

---

## Stage D — v0.2.0 Studio Features & Workflow Polish
- [x] **Live PipeWire Control (`pw-cli`):** Managed live PipeWire filter-chain runner (`pipewire -c`), automatic playback stream routing (`pactl`), and real-time `pw-cli` slider/preamp synchronization without restarting or reloading the graph
- [x] **Live Audio Monitor Tap:** Real system loopback capture (`parec`) feeding `SpectrumAnalyzer` and independent stereo Peak + RMS metering alongside DSP Test Signal mode (`Pink`, `White`, `Multi`, `Sweep`)
- [x] **Parametric EQ & AutoEQ Import/Export:** Per-band frequency, filter type (`LS`, `PK`, `HS`, `HPF`, `LPF`, `Notch`), Q-factor editing, dedicated HPF/LPF strip, A/B comparison slots, preset search & categories, and AutoEQ / Equalizer APO `.txt` / JSON / TOML import/export modal
- [x] **Per-Device Profiles:** Pin saved presets to specific output devices and auto-switch curves on device selection
- [x] **Undo / Redo & Global Studio Shortcuts:** Bounded 64-step drag-coalesced `EqHistory` with toolbar `↶`/`↷` buttons and keyboard shortcuts (`Ctrl+Z/Y`, `Ctrl+S`, `Ctrl+I`, `Space`, `A/B`, `1–0`, `Up/Down`)
- [x] **Interactive Graph Precision & Peak-Hold:** `±15 dB` / `±6 dB` vertical zoom, FFT spectrum peak-hold trace, and hover crosshair with frequency, musical note (`A4`), and EQ readout
- [x] **Stereo Balance & Dual Peak+RMS Metering:** Attenuation-only stereo balance across DSP, PipeWire (`pactl`), and Equalizer APO (`Channel: L/R`) plus overlaid RMS+Peak stereo meters
- [x] **Persistent Backup Discovery & Backup Manager:** Cross-restart `AudioBackend::list_backups()` discovery and clickable Backup Manager modal for browsing and restoring snapshots
- [x] **Master Tone Layer (`Bass / Treble / Tilt EQ`):** Non-destructive post-EQ Master Tone shelf layer (105 Hz Bass, 6 kHz Treble, 1 kHz Mastering Tilt) across DSP, PipeWire, Equalizer APO, AutoEQ export, settings lock-across-presets, and compact GUI strip with graph contour overlay
- [x] **Frequency Response & Spectrum Visual Redesign:** 4 spectrum render modes (`SmoothGradient`, `RtaBars`, `LedMatrix`, `MinimalLine`), studio RTA slope tilt (`0 / 3 / 4.5 dB/oct`), persisted FFT smoothing, per-vertex gradient EQ curve fills, `SUB–AIR` frequency zone strips, live floating drag callout pill, and single-row Graph Card header with Style/RTA popover

## Next Phase (v0.3+) — Backlog
- [ ] **Live GUI Visual Verification:** Run interactive desktop checks on Zorin OS (Wayland/X11) and Windows to verify layout, HiDPI scaling, Thai/English font rendering, and dark/light theme polish
- [~] **System Tray & Native Packaging:** Linux `.deb` packaging with full FreeDesktop hicolor SVG/PNG icons & embedded runtime window icon implemented; remaining: Linux/Windows system tray quick controls (bypass, preset switcher) and build pipelines for `.AppImage`, Flatpak, and Windows MSI/NSIS installers
