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

## Next Phase (v0.2+) — Backlog
- [ ] **Live GUI Visual Verification:** Run interactive desktop checks on Zorin OS (Wayland/X11) and Windows to verify layout, HiDPI scaling, Thai/English font rendering, and dark theme polish
- [x] **Live PipeWire Control (`pw-cli`):** Managed live PipeWire filter-chain runner (`pipewire -c`), automatic playback stream routing (`pactl`), and real-time `pw-cli` slider/preamp synchronization without restarting or reloading the graph
- [ ] **Live Audio Monitor Tap:** Connect real system loopback capture to `SpectrumAnalyzer` for live RTA metering alongside simulated demo fallback
- [ ] **Per-Device Profiles:** Auto-switch EQ presets when output devices change (e.g., Headphones vs. Speakers)
- [ ] **Parametric EQ & AutoEQ Import:** Enable per-band frequency, filter type, and Q-factor editing plus AutoEQ / Equalizer APO `.txt` profile import and A/B comparison slots
- [ ] **System Tray & Native Packaging:** Add Linux/Windows system tray quick controls (bypass, preset switcher) and build pipelines for `.AppImage`, `.deb`, Flatpak, and Windows MSI/NSIS installers
