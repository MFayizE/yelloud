<!-- Ceramic Bento app row card with tinted initial badge, status, custom badge, reset button, and pill slider. -->
<script lang="ts">
  import { app, heard, setAppLevel } from "./app.svelte.ts";
  import type { App } from "./backend.ts";
  import LiquidSlider from "./LiquidSlider.svelte";

  let { program }: { program: App } = $props();

  /** For the letter on a light and on a dark tile. */
  const COLORS = [
    ["#a85200", "#ff8a00"],
    ["#806000", "#ffd400"],
    ["#0369a1", "#38bdf8"],
    ["#047857", "#34d399"],
    ["#6d28d9", "#a78bfa"],
  ];
  const PLAIN = ["#5b6b7f", "#93a3b8"];

  function colorsOf({ id, name }: App) {
    if (/windows|system/i.test(name)) return PLAIN;
    let hash = 0;
    for (const c of id) hash = (hash * 31 + c.charCodeAt(0)) | 0;
    return COLORS[Math.abs(hash) % COLORS.length];
  }

  const level = $derived(program.own ? program.level : app.level);
  const now = $derived(heard(level));
  const initial = $derived((program.name.trim()[0] ?? "?").toUpperCase());
  const [onLight, onDark] = $derived(colorsOf(program));
</script>

<div class="cb-app-card">
  <div class="cb-app-head">
    <div class="cb-app-id">
      <div class="cb-app-icon" style:--on-light={onLight} style:--on-dark={onDark}>{initial}</div>
      <div class="cb-app-info">
        <div class="cb-app-name" title={program.name}>{program.name}</div>
        <div class="cb-app-meta">
          {#if program.playing}
            <span class="playing-dot">● Playing</span>
          {:else}
            <span>Idle</span>
          {/if}
          {#if program.own}
            <span class="custom-tag">Custom</span>
          {/if}
        </div>
      </div>
    </div>

    <div class="cb-app-right">
      {#if program.own}
        <button
          type="button"
          class="cb-chip-btn reset-btn"
          title="Sync back to Everything"
          aria-label="Sync {program.name} back to Everything"
          onclick={() => setAppLevel(program.id, null)}
        >
          <svg width="12" height="12" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M3 12a9 9 0 1 0 3-6.7L3 8" /><polyline points="3 3 3 8 8 8" />
          </svg>
        </button>
      {/if}
      <span
        class="cb-app-val"
        style:color={now > 100 ? "var(--cb-boost-text)" : "var(--cb-text)"}
      >
        {now}
      </span>
    </div>
  </div>

  <LiquidSlider
    across
    wheel={false}
    height={24}
    id={program.id}
    label="Volume of {program.name}"
    {level}
    muted={app.muted}
    bypass={app.paused}
    set={(l) => setAppLevel(program.id, l)}
    reset={() => setAppLevel(program.id, null)}
  />
</div>

<style>
  .cb-app-card {
    background: var(--cb-card);
    border: 1px solid var(--cb-border);
    border-radius: 15px;
    padding: 11px 13px;
    box-shadow: var(--cb-card-shadow);
    display: flex;
    flex-direction: column;
    gap: 8px;
    position: relative;
    overflow: hidden;
  }
  .cb-app-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .cb-app-id {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
  }
  .cb-app-info {
    min-width: 0;
  }
  .cb-app-icon {
    width: 30px;
    height: 30px;
    border-radius: 9px;
    background: var(--cb-chip-bg);
    color: var(--on-light);
    display: grid;
    place-items: center;
    font-size: 12.5px;
    font-weight: 800;
    flex-shrink: 0;
  }
  :global(.cb-theme-dark) .cb-app-icon {
    color: var(--on-dark);
  }
  .cb-app-name {
    font-size: 12.8px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cb-app-meta {
    font-size: 10.5px;
    color: var(--cb-muted);
    display: flex;
    align-items: center;
    gap: 5px;
    margin-top: 1px;
  }
  .playing-dot {
    color: var(--cb-boost-small);
    font-weight: 700;
  }
  .custom-tag {
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--cb-chip-bg);
    font-size: 9.5px;
    font-weight: 600;
  }
  .cb-app-right {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }
  .reset-btn {
    height: 22px;
    padding: 0 6px;
  }
  .reset-btn svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 2.2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .cb-app-val {
    font-size: 19px;
    font-weight: 800;
    letter-spacing: -0.03em;
    font-variant-numeric: tabular-nums;
  }
</style>
