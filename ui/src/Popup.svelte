<!-- What a click on the tray icon opens: Ceramic Bento Tray Flyout -->
<script lang="ts">
  import {
    app,
    deviceName,
    fitPopup,
    heard,
    isReset,
    openWindow,
    reset,
    setAppLevel,
    setLevel,
    setMuted,
    setNight,
    setPaused,
    treatment,
  } from "./lib/app.svelte.ts";
  import BrandMark from "./lib/BrandMark.svelte";
  import LiquidSlider from "./lib/LiquidSlider.svelte";
  import Problem from "./lib/Problem.svelte";
  import Update from "./lib/Update.svelte";

  const playing = $derived(app.apps.filter((a) => a.playing || a.own).slice(0, 3));
  const level = $derived(heard());
  const muted = $derived(app.muted && !app.paused);

  let height = $state(0);
  $effect(() => {
    if (height) void fitPopup(height);
  });
</script>

<div class="cb-flyout" bind:offsetHeight={height}>
  <div class="flyout-head">
    <div class="flyout-id">
      <BrandMark size={22} />
      <div class="flyout-meta">
        <div class="flyout-device" title={deviceName()}>{deviceName()}</div>
        <div class="flyout-sub">Yelloud · {treatment()}</div>
      </div>
    </div>
    <div
      class="flyout-num"
      style:color={muted
        ? "var(--cb-subtle)"
        : level > 100
          ? "var(--cb-boost-text)"
          : "var(--cb-text)"}
    >
      {level}<span class="pct">%</span>
    </div>
  </div>

  <LiquidSlider
    across
    height={32}
    thumbHeight={18}
    label="Volume"
    level={app.level}
    muted={app.muted}
    bypass={app.paused}
    set={setLevel}
    {reset}
    toggleMute={() => setMuted(!app.muted)}
  />

  {#if playing.length > 0}
    <div class="flyout-apps">
      {#each playing as program (program.id)}
        {@const appLevel = program.own ? program.level : app.level}
        {@const now = heard(appLevel)}
        <div class="cb-flyout-app">
          <div class="app-line">
            <span class="app-label">{program.name}</span>
            {#if program.playing}
              <span class="playing">· Playing</span>
            {/if}
            <span
              class="app-num"
              style:color={now > 100 ? "var(--cb-boost-small)" : "var(--cb-text)"}
            >
              {now}
            </span>
          </div>
          <LiquidSlider
            across
            wheel={false}
            height={18}
            thumbHeight={11}
            thumbWidth={5}
            id={program.id}
            label="Volume of {program.name}"
            level={appLevel}
            muted={app.muted}
            bypass={app.paused}
            set={(l) => setAppLevel(program.id, l)}
            reset={() => setAppLevel(program.id, null)}
          />
        </div>
      {/each}
    </div>
  {/if}

  <Problem />
  <Update />
  {#if app.paused}
    <button type="button" class="cb-chip-btn is-bypass" onclick={() => setPaused(false)}>Resume Boost</button>
  {/if}

  <div class="flyout-actions">
    <button
      type="button"
      class="cb-chip-btn"
      disabled={isReset()}
      onclick={reset}
    >
      Back to 100%
    </button>
    <button
      type="button"
      class="cb-chip-btn"
      class:is-current={muted}
      onclick={() => setMuted(!muted)}
    >
      Mute: {muted ? "On" : "Off"}
    </button>
    <button
      type="button"
      class="cb-chip-btn"
      class:is-boost={app.night}
      onclick={() => setNight(!app.night)}
    >
      Night: {app.night ? "On" : "Off"}
    </button>
    <button type="button" class="cb-chip-btn" onclick={openWindow}>Open app</button>
  </div>
</div>

<style>
  .cb-flyout {
    width: 100%;
    background: var(--cb-flyout-bg);
    padding: 14px;
    color: var(--cb-text);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .flyout-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .flyout-id {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .flyout-meta {
    min-width: 0;
  }
  .flyout-device {
    font-size: 13px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .flyout-sub {
    font-size: 10.5px;
    color: var(--cb-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .flyout-num {
    font-size: 28px;
    font-weight: 800;
    letter-spacing: -0.04em;
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;
    line-height: 1;
  }
  .flyout-num .pct {
    font-size: 13px;
    color: var(--cb-subtle);
    font-weight: 600;
    margin-left: 1px;
  }

  .flyout-apps {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .cb-flyout-app {
    background: var(--cb-card-2);
    border: 1px solid var(--cb-border);
    border-radius: 11px;
    padding: 8px 10px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .app-line {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 11.5px;
  }
  .app-label {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .playing {
    color: var(--cb-boost-small);
    font-size: 10px;
    font-weight: 700;
    flex-shrink: 0;
  }
  .app-num {
    font-family: var(--font-mono);
    font-weight: 700;
    flex-shrink: 0;
    margin-left: auto;
    padding-left: 4px;
  }

  .flyout-actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
</style>
