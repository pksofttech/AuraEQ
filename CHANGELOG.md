# Changelog

All notable changes to **AuraEQ** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-12

### Added
- Initial Rust Edition 2024 multi-crate workspace with workspace-wide `unsafe_code = "forbid"`.
- `aura-dsp`: 10-band RBJ biquad graphic equalizer (`31 Hz – 16 kHz`, `±15 dB`), soft-knee anti-clipping limiter, exact frequency response evaluator, 2048-point `rustfft` 64-band spectrum analyzer, and DSP test signal generator.
- `aura-audio-core`: Platform-agnostic `AudioBackend` trait, `AudioDevice`, `ConfigBackup`, `AudioError`, and `SafetyGuard` feedback-loop protection.
- `aura-presets`: 10 built-in audio presets (`Flat`, `Bass Boost`, `Vocal Clarity`, `Rock`, `Electronic`, `Jazz`, `Classical`, `Acoustic`, `Gaming`, `Late Night`) plus user preset management with JSON and TOML import/export.
- `aura-settings`: Atomic persistent settings store with English/Thai language preferences and safe defaults (`auto_apply_to_system = false`).
- Project documentation, SVG logo, Linux/Windows guides, validation scripts, and packaging skeletons.
