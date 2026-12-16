# Master Architecture & Implementation Plan (Windows First)

## 1. Vision & Design Principles

Build an open-source, ultra-low-distortion system volume booster for Windows that beats proprietary tools (Letasoft, Boom 3D, FxSound) on **clarity, safety, zero-bloat performance, and transparency**:

1. **Zero Code Injection:** Never inject DLLs into browsers, games, or media players.
2. **Real-Time Audio Safety:** Zero heap allocations, zero locks/mutexes, and zero syscalls inside the DSP audio callback.
3. **True Loudness, Not Just Gain:** Combine K-weighted LUFS AGC, noise-gated upward/multiband compression, speaker-aware HPF + psychoacoustic harmonics, and an oversampled lookahead true-peak limiter.
4. **Windows-Native UX:** Seamless volume-key sync, automatic headphone/Bluetooth hot-plug switching, per-preset profiles, and optional per-app bypass.
5. **Cross-Platform Core from Day 1:** OS-agnostic DSP crate (`osb-dsp`) so Linux (PipeWire) and macOS (`AudioServerPlugIn`) plug straight into the same audio engine later.

---

## 2. Recommended Tech Stack

| Layer | Choice | Rationale |
| :--- | :--- | :--- |
| **DSP Core (`osb-dsp`)** | **Rust** (`#![no_std]` + `alloc` only at init, SIMD/auto-vectorized `f32`/`f64`) | Compile-time memory safety, zero GC pauses, fearless lock-free ring buffers (`ringbuf`), native `ebur128` & `biquad`/`rubato` crates, trivial C-ABI FFI. |
| **Windows Audio Engine (`osb-win-engine`)** | **Rust** (`windows` crate: WASAPI, `MMCSS`, `IMMNotificationClient`, `IAudioEndpointVolume`) | Direct zero-overhead COM/Win32 bindings without C++ header/ABI sprawl. |
| **Virtual Audio Driver (`drivers/windows`)** | **C++ / WDK** (`ACX` or `SysVAD` / `VirtualDrivers/Virtual-Audio-Driver` evaluation) | Required only for the Windows virtual playback endpoint. Kept minimal ("dumb pipe") so all intelligence stays in Rust user-space. |
| **Optional Native APO (`osb-win-apo`)** | **C++20** (ATL/COM `CBaseAudioProcessingObject`) linking `osb-dsp-ffi` | Provides an optional zero-virtual-device mode for power users/devs. |
| **Daemon & IPC (`osb-daemon`)** | **Rust** + Windows Named Pipes (`\\.\pipe\osb-control`) + lock-free atomic snapshot/triple-buffer for live meters | Decouples UI from audio thread; audio continues smoothly even when UI window is closed to tray. |
| **Desktop & Tray UI (`ui/`)** | **Tauri 2 (Rust + TypeScript/Svelte or React)** or **egui/Slint** *(Decision Gate in Phase 0)* | Tauri 2 leverages WebView2 already on Windows 11 (small installer, crisp meters/EQ curves) while sharing Rust types directly; `egui` is an ultra-light single-binary alternative. |

> **Local Environment Note:** Currently this machine has Python 3.11, Node.js, .NET, Git, and a partial VS 2022 folder, while `rustc`/`cargo`, full MSVC C++ Build Tools, and WDK are not yet installed. Phase 0 includes installing `rustup` + VS Build Tools (C++ Desktop) and WDK (when testing the virtual driver).

---

## 3. System Architecture (Windows)

```text
+-------------------------------------------------------------------------+
| Any Windows App (Chrome, VLC, Zoom, Games, Spotify, Discord)            |
+-----------------------------------+-------------------------------------+
                                    | WASAPI Shared / Spatial
                                    v
+-------------------------------------------------------------------------+
| [Primary Mode] Virtual Playback Endpoint ("Open Sound Booster")         |
|  - Signed WaveRT/SysVAD/ACX Virtual Speaker                             |
|  - Exposes 44.1 / 48 / 96 / 192 kHz, Stereo (and optional 5.1/7.1)      |
+-----------------------------------+-------------------------------------+
                                    | Event-Driven WASAPI Loopback/Capture
                                    v
+-------------------------------------------------------------------------+
| osb-daemon / osb-win-engine (MMCSS "Pro Audio" High-Priority Thread)    |
|                                                                         |
|  1. Capture -> Lock-Free SPSC Ring Buffer                               |
|  2. Clock-Drift Monitor (PI/PID) -> Adaptive Fractional Resampler       |
|  3. osb-dsp Chain (32-bit/64-bit float, zero allocations):              |
|     [Input Gain] -> [HPF + Optional Virtual Bass] -> [Presence EQ]      |
|     -> [Noise-Gated Multiband/Upward Comp] -> [LUFS AGC]                |
|     -> [4x Oversampled Lookahead True-Peak Limiter @ -0.5 dBTP]         |
|  4. Lock-Free Meter Ring -> UI (LUFS, Gain Reduction, Spectrum, Peaks)  |
+-----------------------------------+-------------------------------------+
                                    | Event-Driven WASAPI Render
                                    | (Shared Mode OR Exclusive Mode)
                                    v
+-------------------------------------------------------------------------+
| Physical Audio Endpoint (Speakers, USB DAC, Headphones, Bluetooth)      |
|  - Monitored via IMMNotificationClient (auto-follow hotplug/default)    |
|  - Volume/Mute synced via IAudioEndpointVolumeCallback                  |
+-------------------------------------------------------------------------+
```

---

## 4. Detailed DSP Engine Specification (`osb-dsp`)

All internal processing runs in **32-bit float** (`f32`) with **64-bit float (`f64`) accumulators** for biquad/IIR filters and RMS/LUFS integrators to eliminate quantization noise and denormal slowdowns (with FTZ/DAZ enabled on the audio thread).

### Stage-by-Stage Signal Flow

1. **Input Trim & DC Blocker**
   - 1st-order DC-blocking filter (~5 Hz) prevents DC offset from eating limiter headroom.
2. **Speaker Protection High-Pass Filter (HPF)**
   - 2nd or 4th-order Butterworth/Linkwitz-Riley HPF (Bypass / 60 Hz / 90 Hz / 120 Hz).
   - Crucial for laptop/monitor speakers where <100 Hz causes excursion clipping and limiter pumping.
3. **Psychoacoustic Virtual Bass (Optional Toggle)**
   - Extracts low band (`40–110 Hz`), generates controlled even/odd harmonics (`80–220 Hz`) via asymmetric soft waveshaping + bandpass filter, and mixes gently back into the main path.
4. **Equal-Loudness Presence & Air Shaping (Parametric EQ)**
   - User-tunable 5–10 band parametric EQ + built-in Fletcher–Munson loudness curve option (e.g., gentle `+2.5 dB` presence shelf/bell around `2.5–3.5 kHz` for dialogue clarity).
5. **3-Band Upward / Downward Compressor**
   - Linkwitz-Riley 4th-order (`LR4`, 24 dB/oct, phase-coherent sum) crossovers at e.g. `200 Hz` and `3.5 kHz`.
   - **Upward expansion/compression** lifts quiet passages (`-45 dBFS` to `-20 dBFS`) up to a configurable boost ratio (`1.2:1` to `2.5:1`), **gated below `-55 dBFS`** so background noise/hiss is not amplified during silence.
   - Prevents loud bass hits from ducking vocals or treble.
6. **Smart LUFS Loudness Leveler (AGC)**
   - K-weighted (`ITU-R BS.1770-4`) momentary (`400 ms`) & short-term (`3 s`) loudness estimator.
   - Applies smooth gain toward a target LUFS (`-16` to `-8 LUFS`, scaled by user's Master Boost slider `100%`–`500%` or `0 dB` to `+24 dB`).
   - Hold/freeze logic during silence or speech pauses to prevent "breathing" noise floors.
7. **Final Stage: 4× Oversampled Lookahead True-Peak Limiter**
   - **Lookahead buffer:** `3.0 ms` (144 samples @ 48 kHz) — trades a tiny fixed 3 ms delay for completely transparent transient limiting.
   - **Oversampling:** 4× polyphase FIR upsampling on the sidechain peak detector to detect inter-sample peaks (ISPs).
   - **Ceiling:** `-0.5 dBTP` default (`-0.2` to `-2.0 dBTP` configurable). Guarantees Windows' `CAudioLimiter` stays completely idle in Shared Mode.
   - **Auto-Release:** Program-dependent dual-stage release (fast transient recovery + slow RMS release) to prevent pumping.

### Built-in Smart Presets
- **Clean Boost (Default):** Gentle LUFS leveling + 3-band upward comp + Lookahead limiter. Safe for headphones & music.
- **Laptop Speakers:** `100 Hz` HPF + Virtual Bass harmonics + `+3 dB` vocal presence + aggressive upward leveling. Huge perceived volume gain on tiny speakers.
- **Movie / Dialogue ("Night Mode"):** Strong upward compression on Mid band (`200 Hz–3.5 kHz`) + tight downward peak control on explosions.
- **Voice / Meetings (Zoom/Discord):** `120 Hz` HPF + `2–4 kHz` clarity boost + speech-band AGC.
- **Pure / Bypass:** Bit-transparent pass-through (`0 dB` gain) for A/B comparison.

---

## 5. Windows-Specific Engineering Details

### A. Clock Drift & Adaptive Resampling (ASRC)
- Virtual endpoint and physical DAC run on independent clocks.
- A lock-free SPSC ring buffer (target fill: e.g. `10 ms`–`20 ms` configurable latency mode: *Low Latency 10 ms* vs *Balanced 20 ms* vs *Safe 40 ms*) bridges capture and render threads.
- Every render period, a damped PI controller measures smoothed ring-buffer fill error and adjusts the fractional resampling ratio within `±0.5%` (typically `±0.002%`–`±0.02%` in practice), using a deadzone (`±5%` of target buffer) so audio pitch remains untouched during steady-state playback.

### B. Device Management & Volume Key Integration
- **Virtual Device Takeover & Recovery:** On startup, remember the user's previous default playback device as the physical output target and set *"Open Sound Booster"* as the Windows default playback endpoint. On clean exit/crash-recovery (watchdog or Windows service), restore the original default device so the user never loses sound.
- **Hot-plug Awareness (`IMMNotificationClient`):** When headphones or Bluetooth earbuds are plugged in / powered on and Windows auto-switches default device, detect the change, route output to the newly connected physical device, and re-assert *"Open Sound Booster"* as default (with a clear tray notification and "Excluded Devices" list).
- **Hardware Volume Sync (`IAudioEndpointVolumeCallback`):** Pressing keyboard Vol+/Vol-/Mute modifies the virtual endpoint's scalar volume. We mirror those changes smoothly to the physical endpoint (or apply the Windows scalar volume inside our float DSP chain *before* or *after* the limiter depending on mode, keeping physical DAC at a matched level).
- **Sleep / Hibernate & Format Changes:** Listen for `OnPropertyValueChanged` (e.g., user changes sample rate from 48 kHz to 96 kHz in Windows Sound settings) and `PBT_APMRESUMEAUTOMATIC` to rebuild WASAPI streams cleanly without glitches.

### C. Windows Driver Signing Strategy (Crucial for Open Source)
Kernel drivers (`.sys`) on Windows 10/11 with Secure Boot enabled **must** carry a Microsoft Attestation or WHQL signature:
1. **Local Development (Phase 0–2):**
   - Option 1: Enable Windows `testsigning` in a VM or dev machine for custom ACX/SysVAD builds.
   - Option 2: Use a pre-signed open-source virtual driver (evaluating MIT-licensed `VirtualDrivers/Virtual-Audio-Driver` pre-signed releases) OR our optional **COM APO backend (`osb-win-apo`)** during DSP & engine prototyping so we don't block on driver signing while building the core product!
2. **Production Distribution (Phase 4):**
   - Package our clean, minimal **ACX/SysVAD virtual endpoint driver** (branded *"Open Sound Booster"*, supporting Stereo + 5.1/7.1, 44.1–192 kHz, Windows Sonic) and sign via **Microsoft Hardware Partner Center Attestation** (and open-source CI automation such as **SignPath Foundation** for user-mode binaries/installer).

---

## 6. Phased Implementation Roadmap

### Phase 0: Environment & Prototyping Foundation
- [ ] Confirm project name & license (e.g., MIT or Apache-2.0 for core/driver, or GPL-3.0 if linking any GPL dependencies — recommend **MIT / Apache-2.0** dual license for maximum adoption).
- [ ] Install toolchain: Rust (`rustup` + `stable-x86_64-pc-windows-msvc`), MSVC Build Tools (C++ Desktop), and WDK (for Phase 2B/4 driver work).
- [ ] Initialize Cargo workspace (`osb-dsp`, `osb-dsp-ffi`, `osb-win-engine`, `osb-daemon`).
- [ ] Finalize UI framework choice (**Tauri 2** vs **egui**).

### Phase 1: Pure DSP Core & Offline Verification Lab (`osb-dsp`)
- [ ] Implement `#![no_std]` DSP primitives: DC blocker, Biquad/LR4 crossovers, 3-band upward/downward compressor with noise gate, K-weighted BS.1770/LUFS meter & AGC, 4× oversampled lookahead true-peak limiter, and virtual bass harmonic generator.
- [ ] Build CLI/Python test harness (`tests/`) running on real WAV files (quiet speech, dynamic movie scene, hot-mastered EDM, sine sweeps).
- [ ] Verify:
  - Zero clipping (`True Peak <= -0.5 dBTP` across all inputs).
  - Measurable LUFS increase (`+8` to `+18 LU` on quiet sources) with low THD+N on steady tones.
  - Zero allocations on `process()` (verified via custom test allocator).
  - Real-time CPU budget `< 1.5%` single core @ 48 kHz stereo.

### Phase 2: Windows Audio Engine & Interception (`osb-win-engine`)
- [ ] Implement WASAPI Event-Driven Capture + Render loop with `AvSetMmThreadCharacteristicsW("Pro Audio")`.
- [ ] Implement SPSC lock-free ring buffer + PI clock-drift controller + adaptive fractional resampler (`rubato` / custom Hermite/sinc).
- [ ] Implement `IMMNotificationClient` (hot-plug, default device tracking, loop prevention) and `IAudioEndpointVolumeCallback` (hardware volume keys & mute sync).
- [ ] Add optional **WASAPI Exclusive Output Mode** (bypassing Windows `CAudioLimiter` completely when desired).
- [ ] Integrate Virtual Endpoint Driver for seamless installation & auto-routing, plus optional `osb-win-apo` COM wrapper for zero-virtual-device power users.

### Phase 3: Daemon, IPC & Desktop UI
- [ ] Build `osb-daemon` with Windows Service / background tray lifecycle, crash-safe default-device restoration, and Named Pipe IPC.
- [ ] Build clean, modern UI:
  - Hero Boost dial (`100%`–`500%` / `0` to `+20 dB` target boost) + single-click ON/OFF bypass.
  - Live real-time Input/Output LUFS meters, True-Peak bar, and Gain Reduction meter.
  - Built-in smart presets (*Clean Boost*, *Laptop Speakers*, *Movie Night Mode*, *Voice/Meetings*) + expandable Parametric EQ & Advanced DSP drawer.
  - Global hotkey support (e.g., `Ctrl+Alt+Up/Down`, `Ctrl+Alt+B` toggle) and System Tray quick menu.

### Phase 4: Hardening, Packaging & Signing
- [ ] Stress-test sleep/wake, Bluetooth HFP/A2DP switching, rapid plug/unplug, sample-rate mismatches (44.1 ↔ 48 ↔ 96 kHz), and long 24-hour soak tests (verifying zero drift dropouts).
- [ ] Build signed installer (MSI/NSIS/WiX) with driver install/uninstall rollback safety.
- [ ] Driver attestation signing & release automation.

### Phase 5 & 6: Cross-Platform Expansion (After Windows v1.0)
- **Linux (`osb-linux-pipewire`):** Native PipeWire virtual sink + filter node (`pipewire-rs`) calling `osb-dsp` directly.
- **macOS (`osb-macos-hal`):** `AudioServerPlugIn` CoreAudio HAL driver linking `osb-dsp-ffi` + shared UI.
