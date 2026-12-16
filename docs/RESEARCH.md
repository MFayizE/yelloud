# Technical Research: Building the Ideal Open-Source System Volume Booster

This document captures our architectural, OS-level, and DSP research before writing production code. Our goal is to outperform commercial boosters (like Letasoft Sound Booster) on **sound quality, stability, security, latency, and cross-platform portability**.

---

## 1. Why Existing Boosters Fall Short

| Tool | Interception Method | DSP / Boost Quality | Main Weaknesses |
| :--- | :--- | :--- | :--- |
| **Letasoft Sound Booster** | Code Injection + Legacy APO | Static gain + basic limiter (`SuperBoost` clips) | Process injection breaks sandboxed/anti-cheat apps, triggers AV false positives, risks crashes, and relies on rough gain scaling. |
| **Equalizer APO** | COM APO via `FxProperties` Registry | Parametric EQ / VST host (no built-in smart loudness) | Requires `DisableProtectedAudioDG = 1` (weakens `audiodg.exe` DRM/PPL isolation), breaks when Windows Updates or OEM drivers reset `FxProperties`, bypassed by Exclusive/ASIO. |
| **FxSound** | Virtual Audio Driver (`fxvad`) + User-mode DSP | Psychoacoustic clarity, bass, dynamic boost | Hijacks default device; virtual driver requires Microsoft attestation signing for builds; adds one buffer hop of latency. |
| **Windows Built-in Loudness EQ** | OEM/Microsoft APO | Basic single-band AGC | Missing on many USB/Bluetooth/modern drivers; non-tunable; often pumps badly on music. |

---

## 2. Deep Dive: Windows Audio Interception Options

### Option A: Code Injection / API Hooking (Rejected)
Injecting a DLL into Chrome, Edge, Discord, or games to hook WASAPI/DirectSound/WaveOut:
- Blocked by Chromium's Audio Service sandbox, Code Integrity Guard (CIG), and Protected Process Light (PPL).
- Flagged by kernel anti-cheats (Vanguard, Easy Anti-Cheat, BattlEye) and EDR/antivirus software.
- Impossible to port cleanly to Linux or macOS.

### Option B: Process Loopback (`AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS`) (Rejected for primary boost)
Windows 10 (build 20348+) / Windows 11 supports capturing audio from a specific process tree via `ActivateAudioInterfaceAsync`.
- **Fatal flaw for boosting:** You cannot mute the original app via `ISimpleAudioVolume` while capturing its loopback, because loopback taps *post-session-volume* (muting the app mutes the loopback). It is designed for recording/screen capture, not inline replacement.

### Option C: Native Windows Audio Processing Object (APO) (`audiodg.exe`)
Implementing `IAudioProcessingObject`, `IAudioProcessingObjectRT`, and `IAudioProcessingObjectConfiguration` in a COM DLL loaded by `audiodg.exe` (`SFX` / `MFX` / `EFX` stages).
- **Pros:**
  - Zero added buffer latency (runs inline in Windows' 32-bit float mixing graph).
  - Transparent UX: real speakers/headphones remain the default Windows endpoint; volume keys and Bluetooth switching work natively.
  - No kernel `.sys` driver required.
- **Cons & Windows 11 24H2+ Realities:**
  - **`audiodg.exe` Code Integrity / PPL:** Unless the APO is packaged with a hardware driver/Extension INF signed via Microsoft Hardware Partner Center, `audiodg.exe` refuses to load unsigned/standard-Authenticode APOs unless `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Audio\DisableProtectedAudioDG = 1` is set.
  - **Fragility:** Windows feature updates (e.g., 24H2) and Realtek/Intel SST driver updates frequently overwrite `MMDevices\Audio\Render\{GUID}\FxProperties`, silently disabling registry-hooked APOs.
  - **Child APO wrapping bugs:** Wrapping OEM APOs (`CoCreateInstance` / `IsInputFormatSupported`) frequently fails on Bluetooth HFP/A2DP or Dolby/Nahimic endpoints.
  - **Bypassed by WASAPI Exclusive / ASIO.**

### Option D: Virtual Audio Device + User-Mode WASAPI Bridge (Primary Recommended Architecture)
A virtual playback device (WDM/WaveRT or ACX kernel driver) receives system audio, a high-priority (`MMCSS Pro Audio`) user-mode service pulls the stream, runs our DSP chain, and outputs to the real physical endpoint.
- **Pros:**
  - Works uniformly with browsers, UWP apps, anti-cheat games, Bluetooth, USB DACs, and HDMI.
  - Immune to OEM Realtek/Waves/Nahimic APO conflicts and Windows Update `FxProperties` resets.
  - **Can bypass Windows `CAudioLimiter` completely** when outputting to the physical DAC in WASAPI Exclusive mode (optional audiophile mode), OR keep `CAudioLimiter` idle in Shared mode by peaking at `-0.5 dBTP`.
  - Matches **macOS (`AudioServerPlugIn` virtual device)** and **Linux (PipeWire virtual sink)** 1-to-1 conceptually, keeping UI/UX identical across all 3 OSes.
- **Cons & How We Solve Them:**
  1. **Kernel Driver Signing:** Modern Windows 10/11 (with Secure Boot) requires Microsoft Attestation Signing for any `.sys` kernel driver.
     - *Dev strategy:* Test-signing (`bcdedit /set testsigning on`) during local driver dev, or use an existing signed open-source virtual driver during early prototyping (e.g., evaluating MIT-licensed `VirtualDrivers/Virtual-Audio-Driver` or building an `ACX` driver and submitting via Partner Center / SignPath).
     - *Zero-driver fallback:* Because our DSP core is decoupled behind a `AudioTransport` abstraction, we can also offer an **APO Transport** (`osb-win-apo`) for local/dev users or environments where installing a virtual driver is undesirable.
  2. **Clock Drift:** Virtual device timer clock vs. physical DAC crystal oscillator drift over time (e.g., 48,000.0 Hz vs 48,000.5 Hz).
     - *Solution:* Lock-free SPSC ring buffer monitored by a damped **PI/PID controller** driving a high-quality **asynchronous fractional resampler** (e.g., `rubato` / sinc or cubic Hermite interpolation) with a small deadzone so pitch shifts remain completely inaudible (<0.05%).
  3. **Volume Keys & Hot-plugging:** Keyboard volume keys change the virtual endpoint's `IAudioEndpointVolume`, not the physical DAC.
     - *Solution:* Subscribe to `IAudioEndpointVolumeCallback` on the virtual device and mirror volume/mute changes to the physical device (or apply volume cleanly in 64-bit/32-bit float before the limiter, while pinning the physical DAC or mirroring gain intelligently) + subscribe to `IMMNotificationClient` to follow newly plugged headphones/Bluetooth devices automatically while preventing routing loops.

---

## 3. Windows Audio Engine Internals: `CAudioLimiter` & Headroom

1. Windows mixes shared-mode streams in **32-bit IEEE float**, where sample values above `1.0` (`0 dBFS`) do not clip mathematically inside the mixer.
2. However, at the end of the shared-mode graph—right before handing samples to the audio driver—Windows inserts a hardcoded system APO: **`CAudioLimiter`** (`{D69E0717-DD4B-4B25-997A-DA813833B8AC}`).
3. If a booster naively multiplies audio by 3×–5×, signals slam into `CAudioLimiter`, causing harsh compression pumping and harmonic distortion.
4. **Rule for our DSP:** Never let the processed output exceed **`-0.5 dBTP`** (unless the user explicitly enables an unregulated clipping override, which we should discourage). By handling dynamic compression and true-peak limiting *ourselves* before Windows sees the signal, `CAudioLimiter` never engages and audio stays clean.

---

## 4. Audio Engineering: How to Maximize Perceived Loudness Cleanly

Increasing **perceived loudness (LUFS / sones)** is fundamentally different from multiplying peak amplitude:

1. **Sub-Bass High-Pass Filtering (Speaker-Aware HPF):**
   - Small laptop/monitor drivers cannot reproduce 20–90 Hz. Sub-bass consumes massive peak headroom and triggers limiters, causing vocals to pump.
   - A 24 dB/oct Linkwitz-Riley or Butterworth HPF (configurable: Off for good headphones, 80–120 Hz for laptop speakers) immediately frees 3–8 dB of usable headroom.
2. **Psychoacoustic Virtual Bass (Optional Harmonic Synthesizer):**
   - Synthesizes controlled 2nd and 3rd harmonics of filtered low frequencies (missing-fundamental effect), preserving perceived bass warmth on small speakers without wasting excursion/headroom.
3. **Multi-Band & Upward Compression (The Secret Weapon for Quiet Media):**
   - Quiet movies, YouTube videos, and voice calls have high crest factors (dialogue at `-28 LUFS`, transients at `-1 dBFS`).
   - A 3-band crossover (e.g., Low < 200 Hz, Mid 200 Hz–3.5 kHz, High > 3.5 kHz) with **upward compression** lifts quiet passages without crushing loud transients or muddying the whole mix when bass hits.
4. **Real-Time LUFS / BS.1770 Loudness AGC:**
   - Measures short-term loudness (`ITU-R BS.1770-4` K-weighting) and smoothly applies makeup gain toward a user target (e.g., `-14` to `-9 LUFS`) with noise-gate protection (so background room hiss/silence isn't boosted during quiet pauses!).
5. **Equal-Loudness (Fletcher–Munson) Presence Contour:**
   - Human hearing peaks in sensitivity around `2–4.5 kHz`. A subtle dynamic presence boost improves speech clarity and perceived volume at lower SPL.
6. **4× Oversampled Lookahead True-Peak Limiter:**
   - **Lookahead (2–5 ms):** Lets gain reduction ramp smoothly before a transient arrives—virtually eliminating distortion.
   - **4× Oversampling:** Catches inter-sample peaks (ISPs) that exceed `0 dBFS` during DAC reconstruction.
   - **Ceiling:** Configurable `-1.0` to `-0.2 dBTP` (default `-0.5 dBTP`).

---

## 5. Cross-Platform Path (Phase 2 & 3 Preview)

Keeping the entire DSP engine in a **`#![no_std]`-compatible Rust library (`osb-dsp`)** with zero allocations on the audio thread and a clean C ABI (`osb-dsp-ffi`) gives us direct portability:

| Platform | Interception / Audio Routing Backend | Key Advantage |
| :--- | :--- | :--- |
| **Windows (MVP)** | Primary: Virtual Endpoint Driver (`WaveRT`/`ACX` or `SysVAD`) + WASAPI Event-Driven Bridge<br>Optional: Native COM APO (`SFX`/`MFX`/`EFX`) | Clean isolation, anti-cheat safe, bypasses `CAudioLimiter` |
| **Linux (Phase 2)** | **PipeWire** native filter node (`pipewire-rs`) or `libpipewire-module-filter-chain` virtual sink (LV2/LADSPA wrapper around `osb-dsp-ffi`) | Zero kernel drivers needed; PipeWire handles clock sync natively |
| **macOS (Phase 3)** | **CoreAudio `AudioServerPlugIn`** (HAL user-space virtual driver, similar to BlackHole) + companion daemon using `osb-dsp-ffi` | Zero kernel extensions (`kext` deprecated); runs purely in user-space HAL |
