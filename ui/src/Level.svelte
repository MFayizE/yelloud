<script lang="ts">
  import {
    app,
    deviceName,
    heard,
    hintSeen,
    isReset,
    reset,
    setLevel,
    setMuted,
    setPaused,
    treatment,
  } from "./lib/app.svelte.ts";
  import ArcWatermark from "./lib/ArcWatermark.svelte";
  import LiquidSlider from "./lib/LiquidSlider.svelte";
  import { formatDb, MARKS, position } from "./lib/scale.ts";
  import WaveSignal from "./lib/WaveSignal.svelte";

  const QUICK_PRESETS = [100, 150, 250, 400];

  const level = $derived(heard());
  const muted = $derived(app.muted && !app.paused);
  const subtitle = $derived(
    [treatment(), app.night && "Night", app.tuning?.name].filter(Boolean).join(" · "),
  );

  const signal = $derived.by(() => {
    if (app.paused) return { text: "Paused", look: "is-paused" };
    if (app.muted) return { text: "Muted", look: "is-muted" };
    if (!app.status.ok) return { text: "Issue", look: "is-muted" };
    if (app.status.text === "Active") return { text: "Active", look: "" };
    // The first word of "Waiting for sound" or "Checking this device…" says enough.
    return { text: app.status.text.replace("…", "").split(" ")[0], look: "is-idle" };
  });
</script>

<div class="cb-card device-card">
  <div class="device-meta">
    <div class="device-name" title={deviceName()}>{deviceName()}</div>
    <div class="device-sub">{subtitle}</div>
  </div>
  <span class="cb-status-pill {signal.look}" title={app.status.text}>
    <WaveSignal animating={signal.text === "Active"} />
    <span>{signal.text}</span>
  </span>
</div>

{#if app.hearing.eased_db < 0}
  <div class="cb-card ear-notice">Turned down {-app.hearing.eased_db} dB to protect your ears</div>
{/if}

<div class="cb-hero-grid">
  <div class="cb-telemetry">
    <ArcWatermark size={110} />

    <div class="telemetry-top">
      <div class="eyebrow">{app.paused ? "A/B Compare" : level > 100 ? "Yelloud Boost" : "Master Level"}</div>
      <div
        class="cb-big-num"
        style:color={muted
          ? "var(--cb-subtle)"
          : level > 100
            ? "var(--cb-boost-text)"
            : "var(--cb-text)"}
      >
        {level}<span class="pct">%</span>
      </div>
      <div class="db-readout">{muted ? "MUTED" : formatDb(level)}</div>
    </div>

    <div class="telemetry-bottom">
      <div class="quick-label">Quick Jump</div>
      <div class="cb-presets-grid">
        {#each QUICK_PRESETS as preset (preset)}
          <button
            type="button"
            class="cb-chip-btn"
            class:is-boost={!app.paused && level === preset && preset > 100}
            class:is-current={!app.paused && level === preset && preset <= 100}
            onclick={() => setLevel(preset)}
          >
            {preset}%
          </button>
        {/each}
      </div>

      <button
        type="button"
        class="cb-chip-btn"
        class:is-bypass={app.paused}
        onclick={() => setPaused(!app.paused)}
      >
        {app.paused ? "Resume Boost" : "A/B Compare"}
      </button>

      <button
        type="button"
        class="cb-chip-btn"
        disabled={isReset()}
        onclick={reset}
      >
        Back to 100%
      </button>
    </div>
  </div>

  <div class="cb-capsule-card">
    <LiquidSlider
      label="Volume"
      level={app.level}
      muted={app.muted}
      bypass={app.paused}
      set={setLevel}
      {reset}
      toggleMute={() => setMuted(!app.muted)}
    />

    <div class="v-ticks-col">
      {#each MARKS as mark (mark)}
        <button
          type="button"
          class="v-tick"
          class:is-unity={mark === 100}
          style:bottom="{position(mark) * 100}%"
          aria-label="Set volume to {mark} percent"
          onclick={() => setLevel(mark)}
        >
          {mark}
        </button>
      {/each}
    </div>
  </div>
</div>

{#if app.show_hint}
  <div class="cb-card tip-card">
    <span class="tip-text">
      Close anytime — Yelloud stays running next to the clock. Missing? Drag from <strong>^</strong>.
    </span>
    <button type="button" class="cb-chip-btn is-boost tip-btn" onclick={hintSeen}>Got it</button>
  </div>
{/if}

<style>
  .device-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .device-meta {
    min-width: 0;
  }
  .device-name {
    font-size: 13.5px;
    font-weight: 700;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .device-sub {
    font-size: 11px;
    color: var(--cb-muted);
    margin-top: 2px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ear-notice {
    padding: 8px 12px;
    font-size: 11px;
    color: var(--cb-boost-small);
    border-color: rgba(255, 212, 0, 0.32);
  }

  .cb-hero-grid {
    flex: 1 0 auto;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(98px, 28%);
    gap: 11px;
    min-height: 245px;
  }

  .cb-telemetry {
    background: var(--cb-card);
    border: 1px solid var(--cb-border);
    border-radius: 16px;
    padding: 15px;
    box-shadow: var(--cb-card-shadow);
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 12px;
    position: relative;
    overflow: hidden;
  }
  .telemetry-top {
    position: relative;
    z-index: 1;
  }
  .eyebrow {
    font-size: 10.5px;
    font-weight: 700;
    color: var(--cb-muted);
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .cb-big-num {
    font-size: clamp(42px, 14.7vw, 58px);
    font-weight: 800;
    letter-spacing: -0.045em;
    line-height: 0.95;
    font-variant-numeric: tabular-nums;
    margin-top: 6px;
  }
  .cb-big-num .pct {
    font-size: clamp(16px, 5.2vw, 21px);
    font-weight: 600;
    color: var(--cb-subtle);
    margin-left: 2px;
  }
  .db-readout {
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--cb-muted);
    margin-top: 5px;
  }

  .telemetry-bottom {
    display: flex;
    flex-direction: column;
    gap: 7px;
    position: relative;
    z-index: 1;
  }
  .quick-label {
    font-size: 10.5px;
    font-weight: 600;
    color: var(--cb-muted);
  }
  .cb-presets-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }

  .cb-capsule-card {
    background: var(--cb-card);
    border: 1px solid var(--cb-border);
    border-radius: 16px;
    padding: 11px 9px;
    display: flex;
    align-items: stretch;
    justify-content: center;
    gap: 6px;
    box-shadow: var(--cb-card-shadow);
  }

  .v-ticks-col {
    position: relative;
    flex: 1;
    min-width: 28px;
    min-height: 210px;
  }
  .v-tick {
    position: absolute;
    left: 0;
    right: 0;
    transform: translateY(50%);
    font-family: var(--font-mono);
    font-size: 10.5px;
    color: var(--cb-subtle);
    text-align: right;
    padding: 2px 3px;
    border-radius: 4px;
    transition: all 0.14s ease;
  }
  .v-tick:hover {
    color: var(--cb-text);
    background: var(--cb-chip-bg);
  }
  .v-tick.is-unity {
    color: var(--cb-text);
    font-weight: 700;
  }

  .tip-card {
    padding: 8px 11px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-shrink: 0;
  }
  .tip-text {
    font-size: 10.8px;
    color: var(--cb-muted);
    line-height: 1.35;
  }
  .tip-btn {
    height: 26px;
    padding: 0 10px;
    font-size: 11px;
    flex-shrink: 0;
  }

  @media (min-width: 520px) {
    .cb-hero-grid {
      grid-template-columns: minmax(0, 1fr) 136px;
    }
    .cb-presets-grid {
      grid-template-columns: repeat(4, 1fr);
    }
  }
</style>
