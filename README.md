# AuraEQ

**AuraEQ** is a modern, safe, cross-platform 10-band system-wide desktop graphic equalizer written in pure safe Rust (`#![forbid(unsafe_code)]`).

**AuraEQ** คือโปรแกรมปรับแต่งเสียง 10-Band Equalizer ระดับระบบ (System-wide) ที่พัฒนาด้วย Rust 100% ปลอดภัยไร้ `unsafe` รองรับทั้ง Linux (PipeWire) และ Windows (Equalizer APO) พร้อมหน้าจอรองรับทั้งภาษาอังกฤษและภาษาไทย

---

## Key Features

- **Precision 10-Band Graphic EQ (`31 Hz – 16 kHz`, `±15 dB`):** 64-bit internal RBJ biquad filters (Low-Shelf, 8× Peaking, High-Shelf) with Transposed Direct Form II processing and denormal protection.
- **Preamp & Anti-Clipping Soft Limiter:** Smooth `tanh` soft-knee limiter with stereo peak metering and one-click auto-headroom calculation.
- **Real-Time Frequency Curve & 64-Band FFT Spectrum:** Zero-allocation `rustfft` spectrum analyzer with optional DSP test signal preview mode.
- **10 Built-in Presets + Custom Presets:** Save, delete, and import/export presets in JSON and TOML.
- **Safe System-Wide Audio Integration:**
  - **Linux (Zorin OS / Ubuntu / Fedora / Arch):** PipeWire `filter-chain` virtual sink (`auraeq_sink`).
  - **Windows 10/11:** Equalizer APO configuration integration.
  - **Backup-Before-Write & Feedback Loop Protection:** Every system config write creates a timestamped backup and blocks self-routing loops.
- **Bilingual UI:** Switch seamlessly between **English (EN)** and **Thai (ไทย)**.

## Workspace Architecture

```text
AuraEQ/
├── crates/
│   ├── dsp/              # aura-dsp: Pure RBJ biquads, limiter, FFT spectrum, test signals
│   ├── audio-core/       # aura-audio-core: AudioBackend trait, SafetyGuard, Backup types
│   ├── presets/          # aura-presets: 10 built-in presets + user JSON/TOML storage
│   ├── settings/         # aura-settings: Atomic AppSettings store (EN/TH, EQ state)
│   ├── backend-linux/    # aura-backend-linux: PipeWire filter-chain backend
│   ├── backend-windows/  # aura-backend-windows: Equalizer APO backend
│   ├── gui/              # aura-gui: egui 0.38 / eframe 0.38 dark studio interface
│   └── app/              # aura-app (bin: auraeq): Entry point & wiring
├── assets/               # SVG branding
├── docs/                 # Architecture, PipeWire & Windows APO guides
├── packaging/            # Linux .desktop entry & Windows packaging notes
└── scripts/              # Validation & local dev helper scripts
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
