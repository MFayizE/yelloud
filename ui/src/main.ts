import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { register, unregisterAll } from "@tauri-apps/plugin-global-shortcut";

interface AudioDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
  is_virtual: boolean;
  sample_rate: number;
  channels: number;
}

interface ApoStatus {
  com_registered: boolean;
  protected_dg_disabled: boolean;
  shm_ready: boolean;
  hooked_endpoints: number;
  apo_stage: number;
  apo_sample_rate: number;
  apo_channels: number;
  apo_heartbeat: number;
  /** Audio is passing through the APO right now. */
  live: boolean;
}

interface EngineTelemetry {
  input_momentary_lufs: number;
  output_momentary_lufs: number;
  output_short_term_lufs: number;
  output_true_peak_dbtp: number;
  agc_gain_db: number;
  limiter_gr_db: number;
  volume_percent: number;
  buffer_fill_pct: number;
  drift_ppm: number;
  is_running: boolean;
  is_idle_silence: boolean;
  underruns: number;
  overruns: number;
}

interface UiSnapshot {
  volume_percent: number;
  preset_id: number;
  bypass: boolean;
  ceiling_dbtp: number;
  exclusive_mode: boolean;
  active_mode: string;
  apo_status: ApoStatus;
  telemetry: EngineTelemetry;
}

const slider = document.getElementById("volume-slider") as HTMLInputElement;
const percentValue = document.getElementById("percent-value")!;
const dbReadout = document.getElementById("db-readout")!;
const zoneTag = document.getElementById("zone-tag")!;
const gaugeArc = document.getElementById("gauge-arc")!;
const btnBypass = document.getElementById("btn-bypass")!;
const statusDot = document.getElementById("status-dot")!;
const modeBadge = document.getElementById("mode-badge")!;
const targetSelect = document.getElementById("target-device") as HTMLSelectElement;
const sourceSelect = document.getElementById("source-device") as HTMLSelectElement;
const chkExclusive = document.getElementById("chk-exclusive") as HTMLInputElement;
const ceilingSelect = document.getElementById("ceiling-select") as HTMLSelectElement;
const btnStartBridge = document.getElementById("btn-start-bridge")!;
const btnPreview = document.getElementById("btn-preview")!;
const btnStop = document.getElementById("btn-stop")!;
const btnRepairApo = document.getElementById("btn-repair-apo")!;
const apoBanner = document.getElementById("apo-banner")!;
const apoTitle = document.getElementById("apo-title")!;
const apoDesc = document.getElementById("apo-desc")!;
const errorMsg = document.getElementById("error-msg")!;

let currentVolume = 100;
let currentBypass = false;

function formatGainDb(percent: number): string {
  if (percent <= 0.1) return "-∞ dB (Muted)";
  if (percent < 100) {
    const db = 40 * Math.log10(percent / 100);
    return `${db.toFixed(1)} dB (Attenuated)`;
  }
  if (Math.abs(percent - 100) < 0.5) return "0.0 dB (Unity)";
  const db = 20 * Math.log10(percent / 100);
  return `+${db.toFixed(1)} dB (+ Smart LUFS)`;
}

function describeZone(percent: number): string {
  if (percent <= 0.5) return "Muted";
  if (percent < 100) return "Clean Attenuation";
  if (percent === 100) return "Unity Gain";
  if (percent <= 220) return "Clean Psychoacoustic Lift";
  if (percent <= 380) return "High Loudness Boost";
  return "Max Safe Boost (True-Peak Limited)";
}

function updateVolumeUi(percent: number) {
  currentVolume = Math.round(Math.min(500, Math.max(0, percent)));
  slider.value = String(currentVolume);
  percentValue.textContent = `${currentVolume}%`;
  dbReadout.textContent = formatGainDb(currentVolume);
  zoneTag.textContent = describeZone(currentVolume);

  const ratio = currentVolume / 500;
  gaugeArc.setAttribute("stroke-dashoffset", (267 * (1 - ratio)).toFixed(1));

  document.querySelectorAll<HTMLButtonElement>(".chip").forEach((chip) => {
    chip.classList.toggle("active", Number(chip.dataset.vol) === currentVolume);
  });
}

async function applyVolume(percent: number) {
  const clamped = Math.round(Math.min(500, Math.max(0, percent)));
  updateVolumeUi(clamped);
  await invoke("set_volume", { percent: clamped });
}

async function refreshDevices() {
  try {
    const devices = await invoke<AudioDeviceInfo[]>("get_devices");
    targetSelect.innerHTML = "";
    sourceSelect.innerHTML = "";

    const virtuals = devices.filter((d) => d.is_virtual);
    const physicals = devices.filter((d) => !d.is_virtual);

    for (const dev of physicals.length ? physicals : devices) {
      const opt = document.createElement("option");
      opt.value = dev.id;
      opt.textContent = `${dev.name}${dev.is_default ? " (Default)" : ""} — ${dev.sample_rate} Hz`;
      if (dev.is_default) opt.selected = true;
      targetSelect.appendChild(opt);
    }

    if (virtuals.length === 0) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "None installed (System APO mode active)";
      sourceSelect.appendChild(opt);
    } else {
      for (const dev of virtuals) {
        const opt = document.createElement("option");
        opt.value = dev.id;
        opt.textContent = `${dev.name} — ${dev.sample_rate} Hz`;
        sourceSelect.appendChild(opt);
      }
    }
  } catch (err) {
    errorMsg.textContent = String(err);
  }
}

function lufsPct(lufs: number): number {
  return Math.min(100, Math.max(0, ((lufs + 60) / 60) * 100));
}

function applyApoStatus(apo: ApoStatus) {
  const ready = apo.com_registered && apo.hooked_endpoints > 0 && apo.shm_ready;
  // Stage 1-2: Windows loaded the DLL and tried to create the APO, but never got to initialize it.
  const rejected = ready && !apo.live && (apo.apo_stage === 1 || apo.apo_stage === 2);
  const ok = ready && !rejected && !currentBypass;
  apoBanner.classList.toggle("ready", ok);
  apoBanner.classList.toggle("missing", !ok);

  if (currentBypass) {
    apoTitle.textContent = "Bypass is ON — Boosting & Mute Paused";
    apoDesc.textContent = "Click 'Bypass: ON' in the top-right to turn Bypass OFF so 0%–500% controls take effect.";
  } else if (rejected) {
    apoTitle.textContent = "System APO Failed to Start";
    apoDesc.textContent =
      "Windows could not start the booster, so audio is playing unchanged. Click 'Install / Repair APO' above, then play something again.";
  } else if (ready && apo.live) {
    apoTitle.textContent = `System APO Active (${apo.hooked_endpoints} playback device${apo.hooked_endpoints > 1 ? "s" : ""})`;
    apoDesc.textContent = `Live in Windows Audio Engine @ ${apo.apo_sample_rate} Hz (${apo.apo_channels}ch) — boosting Chrome, Spotify, VLC, and games.`;
  } else if (ready) {
    apoTitle.textContent = "System APO Installed — Waiting for Audio";
    apoDesc.textContent =
      "Play something and this turns Active. If it stays like this while you hear sound, click 'Install / Repair APO' above.";
  } else {
    apoTitle.textContent = "System APO Not Registered Yet";
    apoDesc.textContent =
      "Click 'Install / Repair APO' above (requires Administrator approval) or install via the Windows Setup installer to boost Chrome and all apps.";
  }
}

function applyTelemetry(t: EngineTelemetry, activeMode: string, apo: ApoStatus) {
  const barIn = document.getElementById("bar-in-lufs")!;
  const barOut = document.getElementById("bar-out-lufs")!;
  const barPeak = document.getElementById("bar-peak")!;
  const barGr = document.getElementById("bar-gr")!;

  barIn.style.width = `${lufsPct(t.input_momentary_lufs)}%`;
  barOut.style.width = `${lufsPct(t.output_momentary_lufs)}%`;
  barPeak.style.width = `${Math.min(100, Math.max(0, ((t.output_true_peak_dbtp + 48) / 48) * 100))}%`;
  barGr.style.width = `${Math.min(100, Math.max(0, (Math.abs(t.limiter_gr_db) / 18) * 100))}%`;

  document.getElementById("val-in-lufs")!.textContent = t.input_momentary_lufs.toFixed(1);
  document.getElementById("val-out-lufs")!.textContent = t.output_momentary_lufs.toFixed(1);
  document.getElementById("val-peak")!.textContent = t.output_true_peak_dbtp.toFixed(1);
  document.getElementById("val-gr")!.textContent = t.limiter_gr_db.toFixed(1);
  document.getElementById("val-agc")!.textContent = `${t.agc_gain_db >= 0 ? "+" : ""}${t.agc_gain_db.toFixed(1)} dB`;
  document.getElementById("val-st-lufs")!.textContent = `${t.output_short_term_lufs.toFixed(1)} LUFS`;

  const driftLabel = document.getElementById("drift-readout")!;
  if (activeMode === "system-apo") {
    driftLabel.textContent =
      apo.live
        ? `APO Inline | ${apo.apo_sample_rate} Hz`
        : "APO Inline | no audio";
  } else {
    driftLabel.textContent = `Buffer ${t.buffer_fill_pct.toFixed(0)}% | Drift ${t.drift_ppm.toFixed(1)} ppm`;
  }

  statusDot.classList.toggle("active", t.is_running && !currentBypass);
  statusDot.classList.toggle("bypassed", currentBypass);
  btnStop.classList.toggle("hidden", activeMode !== "preview" && activeMode !== "bridge");

  modeBadge.textContent = activeMode.toUpperCase();
  modeBadge.classList.toggle("running", t.is_running);
  applyApoStatus(apo);
}

async function syncSnapshot() {
  const snap = await invoke<UiSnapshot>("get_snapshot");
  updateVolumeUi(snap.volume_percent);
  currentBypass = snap.bypass;
  btnBypass.textContent = currentBypass ? "Bypass: ON" : "Bypass: OFF";
  btnBypass.classList.toggle("active", currentBypass);
  chkExclusive.checked = snap.exclusive_mode;

  document.querySelectorAll<HTMLButtonElement>(".preset-btn").forEach((b) => {
    b.classList.toggle("active", Number(b.dataset.preset) === snap.preset_id);
  });

  applyTelemetry(snap.telemetry, snap.active_mode, snap.apo_status);
}

async function setupHotkeys() {
  try {
    await unregisterAll();
    await register("CommandOrControl+Alt+Up", (e) => {
      if (e.state === "Pressed") void applyVolume(currentVolume + 10);
    });
    await register("CommandOrControl+Alt+Down", (e) => {
      if (e.state === "Pressed") void applyVolume(currentVolume - 10);
    });
    await register("CommandOrControl+Alt+B", async (e) => {
      if (e.state === "Pressed") {
        currentBypass = !currentBypass;
        await invoke("set_bypass", { bypass: currentBypass });
        await syncSnapshot();
      }
    });
  } catch {
    // Non-fatal if another app claimed a shortcut
  }
}

slider.addEventListener("input", () => {
  void applyVolume(Number(slider.value));
});

document.getElementById("btn-minus10")!.addEventListener("click", () => {
  void applyVolume(currentVolume - 10);
});

document.getElementById("btn-plus10")!.addEventListener("click", () => {
  void applyVolume(currentVolume + 10);
});

document.querySelectorAll<HTMLButtonElement>(".chip").forEach((chip) => {
  chip.addEventListener("click", () => {
    void applyVolume(Number(chip.dataset.vol ?? 100));
  });
});

document.querySelectorAll<HTMLButtonElement>(".preset-btn").forEach((btn) => {
  btn.addEventListener("click", async () => {
    const presetId = Number(btn.dataset.preset ?? 0);
    await invoke("set_preset", { presetId });
    document.querySelectorAll<HTMLButtonElement>(".preset-btn").forEach((b) => {
      b.classList.toggle("active", b === btn);
    });
  });
});

btnBypass.addEventListener("click", async () => {
  currentBypass = !currentBypass;
  await invoke("set_bypass", { bypass: currentBypass });
  await syncSnapshot();
});

chkExclusive.addEventListener("change", async () => {
  await invoke("set_exclusive_mode", { exclusive: chkExclusive.checked });
});

ceilingSelect.addEventListener("change", async () => {
  await invoke("set_ceiling", { ceilingDbtp: Number(ceilingSelect.value) });
});

btnRepairApo.addEventListener("click", async () => {
  errorMsg.textContent = "";
  try {
    await invoke("repair_system_apo");
    setTimeout(() => void syncSnapshot(), 1500);
  } catch (err) {
    errorMsg.textContent = String(err);
  }
});

document.getElementById("btn-refresh-devices")!.addEventListener("click", () => {
  void refreshDevices();
});

btnStartBridge.addEventListener("click", async () => {
  errorMsg.textContent = "";
  const sourceDeviceId = sourceSelect.value;
  const targetDeviceId = targetSelect.value;
  if (!sourceDeviceId) {
    errorMsg.textContent = "No virtual playback endpoint installed. System APO mode works without one.";
    return;
  }
  try {
    await invoke("start_bridge", { sourceDeviceId, targetDeviceId, latencyMs: 20 });
    await syncSnapshot();
  } catch (err) {
    errorMsg.textContent = String(err);
  }
});

btnPreview.addEventListener("click", async () => {
  errorMsg.textContent = "";
  const targetDeviceId = targetSelect.value;
  if (!targetDeviceId) {
    errorMsg.textContent = "No output device selected.";
    return;
  }
  try {
    await invoke("start_preview", { targetDeviceId });
    await syncSnapshot();
  } catch (err) {
    errorMsg.textContent = String(err);
  }
});

btnStop.addEventListener("click", async () => {
  errorMsg.textContent = "";
  await invoke("stop_audio");
  await syncSnapshot();
});

void (async () => {
  await refreshDevices();
  await syncSnapshot();
  await setupHotkeys();
  await listen("osb-state-changed", () => {
    void syncSnapshot();
  });
  setInterval(async () => {
    const snap = await invoke<UiSnapshot>("get_snapshot");
    applyTelemetry(snap.telemetry, snap.active_mode, snap.apo_status);
  }, 50);
})();
