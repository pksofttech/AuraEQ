# AuraEQ Architecture

## System Overview

AuraEQ separates **pure signal processing**, **platform-agnostic safety contracts**, **persistence**, **OS audio backends**, and **desktop presentation** into isolated crates so each layer is independently testable without requiring real audio hardware or touching live OS configuration files.

```text
                       ┌──────────────────────┐
                       │  aura-app (auraeq)   │
                       │  CLI / Wiring / OS   │
                       └───────┬──────┬───────┘
                               │      │
              ┌────────────────┘      └────────────────┐
              ▼                                        ▼
   ┌────────────────────┐                   ┌───────────────────────┐
   │      aura-gui      │                   │  Platform Backends    │
   │  egui 0.38 / EN-TH │                   │  • aura-backend-linux │
   └────┬──────┬────┬───┘                   │  • aura-backend-win   │
        │      │    │                       └──────────┬────────────┘
        │      │    └───────────────┐                  │
        ▼      ▼                    ▼                  ▼
┌────────────┐ ┌─────────────┐   ┌───────────────────────────┐
│aura-presets│ │aura-settings│   │      aura-audio-core      │
└──────┬─────┘ └──────┬──────┘   │ AudioBackend / SafetyGuard│
       │              │          └─────────────┬─────────────┘
       └──────────────┴───────────┬────────────┘
                                  ▼
                       ┌────────────────────┐
                       │      aura-dsp      │
                       │ RBJ Biquad/FFT/Lim │
                       └────────────────────┘
```

## Real-Time DSP Design (`aura-dsp`)

1. **Precision:** All biquad coefficients (`b0, b1, b2, a1, a2`) and filter delay lines (`z1, z2`) use `f64` to minimize quantization noise in low-frequency bands (31 Hz / 62 Hz at 44.1–192 kHz).
2. **Topology:** Transposed Direct Form II provides superior numerical stability under parameter updates and fast denormal flushing.
3. **Zero-Allocation Hot Path:** `GraphicEqualizer::process_stereo_sample`, `process_interleaved_stereo`, `SoftLimiter::process`, and `SpectrumAnalyzer::{push_samples, compute_bands}` perform zero heap allocations and hold zero locks.
4. **Filter Chain Order:**
   - Input → Preamp scalar gain → 10-band serial biquad cascade (31 Hz Low-Shelf → 8× Peaking → 16 kHz High-Shelf) → Optional Soft Limiter → Peak Meter update → Output.

## Safety Layer (`aura-audio-core`)

- `SafetyGuard::validate_target_device` blocks targeting any AuraEQ virtual sink node (`auraeq`, `aura_eq`, `effect_input.auraeq`, etc.) to prevent feedback loops.
- `SafetyGuard::validate_params` rejects non-finite inputs and sanitizes parameters into strict DSP bounds.
- `ConfigBackup` tracks original file paths, backup copies, and whether each file existed prior to modification so `restore_system_config` can return the system to its exact prior state.
