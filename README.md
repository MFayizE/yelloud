# Open Sound Booster

> High-headroom, distortion-free, open-source system audio booster and psychoacoustic loudness enhancer — built Windows-first, engineered from day one for cross-platform portability (Linux & macOS).

## Status

**Phase:** Research & Architecture Planning  
**Target MVP Platform:** Windows 10 / 11 (x64 & ARM64)  
**Planned Future Platforms:** Linux (PipeWire), macOS (CoreAudio `AudioServerPlugIn`)

## Documentation

- [Technical Research & Trade-off Analysis](docs/RESEARCH.md) — Deep dive into Windows audio internals, driver signing, `CAudioLimiter`, clock drift, DSP theory, and cross-platform portability.
- [Master Architecture & Implementation Plan](docs/ARCHITECTURE_PLAN.md) — Complete system design, DSP chain specification, tech stack, and phased roadmap.

## Planned Repository Structure

```text
open-sound-booster/
├── crates/
│   ├── osb-dsp/            # #![no_std] real-time DSP engine (HPF, multiband/upward comp, LUFS AGC, true-peak limiter)
│   ├── osb-dsp-ffi/        # C-ABI wrapper (.dll/.lib/.a/.so/.dylib) for APOs, PipeWire, and CoreAudio HAL plugins
│   ├── osb-win-engine/     # Windows WASAPI event-driven bridge, ASRC drift PID, MMCSS, device/volume sync
│   ├── osb-win-apo/        # Optional native Windows COM APO (SFX/MFX/EFX) backend
│   └── osb-daemon/         # Background service + IPC server (named pipe / Unix socket)
├── drivers/
│   └── windows/            # Virtual audio endpoint driver packaging / ACX / SysVAD integration notes & INF
├── ui/                     # Desktop app & system tray controller (Tauri 2 or native lightweight UI)
├── tests/                  # Offline WAV test harnesses, THD+N / LUFS / ISP verification benchmarks
└── docs/
    ├── RESEARCH.md
    └── ARCHITECTURE_PLAN.md
```
