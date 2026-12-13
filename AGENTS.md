# AGENTS.md — AuraEQ Engineering Guide

This guide defines mandatory architecture rules, safety boundaries, and validation workflows for AI coding agents and human contributors working on **AuraEQ**.

## 1. Architecture & Crate Boundaries

AuraEQ is organized as a multi-crate Rust workspace (Edition 2024, `resolver = "3"`):

- `crates/dsp` (`aura-dsp`): Pure, deterministic DSP math (10-band RBJ biquad graphic EQ, soft limiter, frequency response curve evaluation, FFT spectrum analyzer, test signal generators). **Zero OS/GUI/IO dependencies.**
- `crates/audio-core` (`aura-audio-core`): Shared `AudioBackend` trait, `AudioDevice`, `AudioError`, `ConfigBackup`, and `SafetyGuard` (feedback loop protection + parameter validation).
- `crates/presets` (`aura-presets`): Built-in and user EQ presets with JSON/TOML serialization and injectable storage directories.
- `crates/settings` (`aura-settings`): Persistent application settings (`AppSettings`, `Language`, `SpectrumSource`) with atomic save and corrupt-file fallback.
- `crates/backend-linux` (`aura-backend-linux`): PipeWire filter-chain config generator, device discovery (`wpctl`/`pactl`), backup/restore, and safe apply.
- `crates/backend-windows` (`aura-backend-windows`): Equalizer APO config generator, backup/restore, and safe apply.
- `crates/gui` (`aura-gui`): `egui 0.38` / `eframe 0.38` desktop interface with English & Thai i18n.
- `crates/app` (`aura-app`, binary `auraeq`): Application entry point wiring logging, settings, presets, OS backend, and GUI.

### Strict Dependency Direction
- `aura-dsp` must NEVER depend on `aura-audio-core`, `aura-gui`, OS backends, or filesystem I/O.
- `aura-audio-core` depends only on `aura-dsp` and lightweight utility crates (`serde`, `thiserror`, `chrono`).
- Platform backends depend on `aura-audio-core` and `aura-dsp`, never on `aura-gui`.
- `aura-gui` interacts with backends strictly via the `AudioBackend` trait.

## 2. Hard Safety & Quality Rules

1. **Zero `unsafe` Code:** `[workspace.lints.rust] unsafe_code = "forbid"` is enabled workspace-wide. Every crate must inherit `[lints] workspace = true`.
2. **Real-Time Non-Blocking DSP Hot Path:**
   - Inside `GraphicEqualizer::process_stereo_sample`, `process_interleaved_stereo`, `SoftLimiter::process`, `SpectrumAnalyzer::push_samples`, and `SpectrumAnalyzer::compute_bands`, NEVER perform heap allocations (`Vec::new`, `String`, `Box`), locks (`Mutex`, `RwLock`), or file/network I/O.
   - Flush denormal floating-point values in biquad state variables (`z1`, `z2`) to prevent CPU spikes.
   - Sanitize all `NaN` / `Inf` inputs before updating coefficients or processing samples.
3. **System Audio Safety (Backup-Before-Write & No Feedback Loops):**
   - **Never** modify real system audio paths (e.g., `~/.config/pipewire/` or `C:\Program Files\EqualizerAPO\config\`) during automated tests or development runs. Always inject temporary paths (`tempfile::TempDir`) in tests.
   - Always create a timestamped backup (`ConfigBackup`) before modifying or writing any system audio configuration file.
   - Never default `auto_apply_to_system` to `true` — system-wide apply must be explicit.
   - `SafetyGuard::validate_target_device` must reject routing AuraEQ's own virtual sink (`auraeq`, `aura_eq`, `effect_input.auraeq`, etc.) into itself to prevent catastrophic feedback loops.
4. **Internationalization (English & Thai):**
   - All user-visible strings in `aura-gui` must support `Language::En` and `Language::Th`.
   - Ensure system font loading is enabled in `eframe` so Thai glyphs render cleanly on Linux (Zorin OS / Ubuntu) and Windows.
5. **GUI API Discipline (`egui 0.38` / `eframe 0.38`):**
   - Use current 0.38 APIs (`App::ui`, `Panel::top`, `CentralPanel::default().show_inside`, `CornerRadius`).

## 3. Validation Commands

Before marking any task complete, run `./scripts/validate.sh` or execute:

```bash
cargo fmt --all -- --check
cargo check --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

All commands must exit with status `0` and zero warnings.

## 4. `TASKS.md` Workflow

Keep `TASKS.md` updated as work progresses using exact status markers:
- `[ ]` Pending
- `[~]` In Progress
- `[x]` Completed
- `[!]` Blocked
