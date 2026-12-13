# AuraEQ

**AuraEQ** is a modern, safe, cross-platform 10-band system-wide desktop graphic equalizer written in pure safe Rust (`#![forbid(unsafe_code)]`).

**AuraEQ** คือโปรแกรมปรับแต่งเสียง 10-Band Equalizer ระดับระบบ (System-wide) ที่พัฒนาด้วย Rust 100% ปลอดภัยไร้ `unsafe` รองรับทั้ง Linux (PipeWire) และ Windows (Equalizer APO) พร้อมหน้าจอรองรับทั้งภาษาอังกฤษและภาษาไทย

---

## Key Features

- **Precision 10-Band Graphic & Parametric EQ (`31 Hz – 16 kHz`, `±15 dB`):** 64-bit internal RBJ biquad filters (`LS`, `PK`, `HS`, `HPF`, `LPF`, `Notch`), dedicated HPF/LPF strip, A/B comparison slots, Undo/Redo history, and studio keyboard shortcuts.
- **Master Tone Layer (`Bass / Treble / Tilt EQ`):** Non-destructive post-EQ shelving & mastering tilt with preset-lock support.
- **Preamp, Stereo Balance & Anti-Clipping Soft Limiter:** Smooth `tanh` soft-knee limiter, stereo L/R balance, dual Peak + RMS metering, and one-click auto-headroom.
- **Real-Time Frequency Curve & 64-Band FFT Spectrum:** Zero-allocation `rustfft` analyzer with 4 spectrum styles, RTA slope calibration, peak-hold trace, hover crosshair, live PipeWire loopback monitor (`parec`), and DSP test signals.
- **15 Built-in Presets, AutoEQ Import & Per-Device Profiles:** Live search & categories, AutoEQ / Equalizer APO `.txt`, JSON, and TOML import/export, plus per-output-device profile pinning.
- **Safe System-Wide Audio Integration:**
  - **Linux (Zorin OS / Ubuntu / Fedora / Arch):** Live PipeWire `filter-chain` virtual sink (`auraeq_sink` + `pw-cli`).
  - **Windows 10/11:** Equalizer APO configuration integration.
  - **Persistent Backup Manager & Feedback-Loop Protection:** Every system config write creates a timestamped backup and blocks self-routing loops.
- **Multi-Theme & Bilingual UI:** 5 studio themes (`Dark Studio`, `Studio Light`, `Midnight Console`, `Analog Warm`, `System`) with seamless **English (EN)** and **Thai (ไทย)** switching.

## Workspace Architecture

```text
AuraEQ/
├── crates/
│   ├── dsp/              # aura-dsp: Pure RBJ biquads, limiter, FFT spectrum, test signals
│   ├── audio-core/       # aura-audio-core: AudioBackend trait, SafetyGuard, Backup types
│   ├── presets/          # aura-presets: 15 built-in presets + user JSON/TOML & AutoEQ .txt import/export
│   ├── settings/         # aura-settings: Atomic AppSettings store (EN/TH, EQ state)
│   ├── backend-linux/    # aura-backend-linux: PipeWire filter-chain backend
│   ├── backend-windows/  # aura-backend-windows: Equalizer APO backend
│   ├── gui/              # aura-gui: egui 0.38 / eframe 0.38 multi-theme studio interface + embedded window icon
│   └── app/              # aura-app (bin: auraeq): Entry point & wiring
├── assets/               # SVG logo + FreeDesktop hicolor PNG icons (48–512 px)
├── docs/                 # Architecture, PipeWire & Windows APO guides
├── packaging/            # Linux .desktop entry & Windows packaging notes
└── scripts/              # Validation, local dev, and Linux .deb packaging scripts
```

## Build & Run

### Prerequisites (Linux — Zorin OS / Ubuntu / Debian)

```bash
sudo apt update
sudo apt install -y build-essential pkg-config libxkbcommon-dev libwayland-dev \
    libgl1-mesa-dev libfontconfig1-dev pipewire wireplumber
```

### Build & Validate

```bash
# Run full formatting, lint, test, and release build suite
./scripts/validate.sh

# Run AuraEQ locally in development mode
./scripts/dev-linux.sh
```

### Build & Install `.deb` Package (Debian / Ubuntu / Zorin OS)

```bash
# Build the .deb package (pass --skip-build if target/release/auraeq is already built)
./scripts/build-deb.sh

# Install system-wide via apt
sudo apt install ./dist/auraeq_0.2.0_amd64.deb

# Uninstall at any time
sudo apt remove auraeq
```

The `.deb` package installs:
- `/usr/bin/auraeq` (with embedded 128×128 runtime window/taskbar icon)
- `/usr/share/applications/auraeq.desktop` (FreeDesktop application launcher)
- FreeDesktop `hicolor` SVG + `48×48`–`512×512` PNG icons and `/usr/share/pixmaps/auraeq.png` fallback
- `postinst` / `postrm` hooks that refresh the system icon and desktop entry caches

Pre-built Linux `.deb`, `.tar.gz`, and Windows `.zip` release artifacts are also published automatically via [GitHub Releases](.github/workflows/release.yml).

### Windows

1. Install [Rust (rustup)](https://rustup.rs/) with MSVC toolchain.
2. (Optional, for system-wide EQ) Install [Equalizer APO](https://sourceforge.net/projects/equalizerapo/).
3. Run:
   ```powershell
   cargo run --release -p aura-app --bin auraeq
   ```

## Safety Notice

AuraEQ **never** auto-applies changes to your system audio configuration on startup (`auto_apply_to_system = false` by default). Always review the generated config preview before clicking **Apply to System**, and use **Restore Backup** at any time to revert system files cleanly.

## License

Licensed under the [MIT License](LICENSE).
