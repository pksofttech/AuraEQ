# AuraEQ — Technical Specification

## 1. Overview

**AuraEQ** is a cross-platform desktop system-wide 10-band graphic equalizer built in pure safe Rust. It combines a high-precision 64-bit internal RBJ biquad DSP engine with non-destructive OS audio backend integration (PipeWire Filter-Chain on Linux, Equalizer APO on Windows) and an interactive hardware-accelerated `egui`/`eframe` UI.

## 2. Audio & DSP Specification

### 2.1 Equalizer Topology
- **Bands:** 10 fixed ISO-aligned octave bands:
  - Band 0: `31 Hz` — **Low-Shelf** (`FilterKind::LowShelf`)
  - Band 1: `62 Hz` — **Peaking** (`FilterKind::Peaking`)
  - Band 2: `125 Hz` — **Peaking** (`FilterKind::Peaking`)
  - Band 3: `250 Hz` — **Peaking** (`FilterKind::Peaking`)
  - Band 4: `500 Hz` — **Peaking** (`FilterKind::Peaking`)
  - Band 5: `1000 Hz` (`1k`) — **Peaking** (`FilterKind::Peaking`)
  - Band 6: `2000 Hz` (`2k`) — **Peaking** (`FilterKind::Peaking`)
  - Band 7: `4000 Hz` (`4k`) — **Peaking** (`FilterKind::Peaking`)
  - Band 8: `8000 Hz` (`8k`) — **Peaking** (`FilterKind::Peaking`)
  - Band 9: `16000 Hz` (`16k`) — **High-Shelf** (`FilterKind::HighShelf`)
- **Band Gain Range:** `-15.0 dB` to `+15.0 dB` (default `0.0 dB`)
- **Preamp Gain Range:** `-15.0 dB` to `+15.0 dB` (default `0.0 dB`)
- **Default Q Factor:** `√2 ≈ 1.41421356` (clamped safely to `[0.1, 18.0]`)
- **Filter Implementation:** Robert Bristow-Johnson (RBJ) Audio EQ Cookbook biquad coefficients computed in `f64`, executed via Transposed Direct Form II (`f64` state) with denormal flushing (`|v| < 1e-24 -> 0.0`).
- **Bypass Mode:** Instant clean pass-through with `0.0 dB` frequency response when disabled.

### 2.2 Anti-Clipping Protection
- **Soft Limiter:** Optional (default enabled) zero-allocation soft-knee `tanh` limiter engaging above `0.94` linear (~`-0.54 dBFS`) and asymptotically capping output strictly inside `[-1.0, 1.0]`.
- **Headroom Recommendation:** Computes `-max_positive_gain_db` clamped to `[-15.0, 0.0]` so users can one-click compensate preamp headroom.
- **Metering:** Real-time stereo peak dBFS meters + clip indicator.

### 2.3 Real-Time Spectrum Analyzer
- **FFT Engine:** `rustfft` with `fft_size = 2048` and pre-computed Hann window.
- **Zero-Allocation Processing:** Pre-allocated ring buffer, FFT complex buffer, and scratch space.
- **Output:** 64 logarithmically spaced frequency bins spanning `20 Hz` to `20 kHz`, reported in dBFS (`[-90.0, 0.0]`) with temporal smoothing.
- **Sources:** `Off` (default), `LiveMonitor`, or explicit `DspTestSignal` (Pink noise, multi-tone harmonic synth, or sine sweep).

## 3. Presets & Settings

### 3.1 Presets
- **10 Built-in Presets:** `Flat`, `Bass Boost`, `Vocal Clarity`, `Rock`, `Electronic`, `Jazz`, `Classical`, `Acoustic`, `Gaming`, `Late Night`.
- **Categories:** `Reference`, `Music`, `Voice`, `Gaming`, `Custom`.
- **User Presets:** Stored in OS config directory (injectable for tests), protected built-ins cannot be deleted, full JSON and TOML import/export.

### 3.2 Persistent Settings
- Stored atomically (write temp file + rename) via `SettingsStore`.
- Graceful fallback to defaults on missing or corrupted files.
- Fields: `language` (`En`/`Th`), `selected_device_id`, `active_preset`, `eq` (`EqParameters`), `window_width` (`1100.0`), `window_height` (`680.0`), `auto_apply_to_system` (default `false`), `spectrum_source` (default `Off`), `show_config_preview`.

## 4. Platform Audio Backends

### 4.1 Linux — PipeWire Filter-Chain (`aura-backend-linux`)
- Generates PipeWire `libpipewire-module-filter-chain` configuration deploying a 10-band biquad chain (`bq_lowshelf`, `bq_peaking`, `bq_highshelf`) + preamp gain node.
- Virtual sink node name: `auraeq_sink` (protected from self-routing by `SafetyGuard`).
- Supports config preview, timestamped backup prior to writing, clean restore, and bypass.

### 4.2 Windows — Equalizer APO (`aura-backend-windows`)
- Generates Equalizer APO `config.txt` / `auraeq.txt` directives (`Preamp`, `Filter: ON LS/PK/HS Fc ... Gain ... Q ...`).
- Supports config preview, timestamped backup prior to writing, clean restore, and bypass.

## 5. User Interface Specification

- **Window Default Size:** `1100 × 680` px.
- **Color Palette (Dark Studio Theme):**
  - Background Canvas: `#101218`
  - Surface / Panel: `#191D27`
  - Primary Accent (Teal / Active Curve): `#00D4AA`
  - Secondary Accent (Violet / Highlights): `#8B5CF6`
  - Primary Text: `#F1F5F9`
- **Localization:** Full toggleable English (`EN`) and Thai (`TH`) interface with native system font support.
- **Layout:**
  - Top bar: Brand mark, Master Bypass toggle, Preset selector, Device selector, Apply / Restore / Config Preview actions, Language toggle.
  - Upper center: Interactive frequency response curve (`20 Hz – 20 kHz`, `±18 dB` view) overlaid with optional 64-band FFT spectrum visualizer.
  - Lower center: Preamp slider + Auto-Headroom button + 10 vertical band sliders (`31 Hz` to `16k Hz`) with numeric dB readouts and double-click reset + Stereo peak meter & Soft Limiter toggle.
