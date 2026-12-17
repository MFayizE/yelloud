<script lang="ts">
  import { app, deviceName, MODES, setMode, setNight } from "./lib/app.svelte.ts";
  import type { Mode } from "./lib/backend.ts";
  import { POINTS, response } from "./lib/curve.ts";
  import { arrows } from "./lib/radio.ts";
  import Switch from "./lib/Switch.svelte";
  import ToneIcon from "./lib/ToneIcon.svelte";

  let { onOpenSheet }: { onOpenSheet: (sheet: "headphones" | "eq") => void } = $props();

  const modes = Object.entries(MODES) as [Mode, (typeof MODES)[Mode]][];

  const sparkline = $derived.by(() => {
    const w = 44;
    const h = 18;
    const padX = 3;
    const padY = 3;
    const iw = w - padX * 2;
    const ih = h - padY * 2;
    const bands = app.equalizer.bands;
    const pts = POINTS.map((hz, i) => {
      const db = bands.length ? response(bands, hz) : 0;
      return {
        x: padX + (i / (POINTS.length - 1)) * iw,
        y: padY + ((12 - Math.max(-12, Math.min(12, db))) / 24) * ih,
      };
    });
    let d = `M ${pts[0].x.toFixed(1)} ${pts[0].y.toFixed(1)}`;
    for (let i = 0; i < pts.length - 1; i++) {
      const p0 = pts[i];
      const p1 = pts[i + 1];
      const mx = ((p0.x + p1.x) / 2).toFixed(1);
      d += ` C ${mx} ${p0.y.toFixed(1)}, ${mx} ${p1.y.toFixed(1)}, ${p1.x.toFixed(1)} ${p1.y.toFixed(1)}`;
    }
    return d;
  });

  const hasCurve = $derived(app.equalizer.bands.some((b) => Math.abs(b.db) > 0.25));
  const curveIsOn = $derived(hasCurve && app.equalizer.on);
</script>

<div class="cb-tone-grid" role="radiogroup" aria-label="Sound above 100 percent">
  {#each modes as [id, { name, about }], i (id)}
    {@const selected = app.mode === id}
    <button
      type="button"
      role="radio"
      aria-checked={selected}
      tabindex={selected ? 0 : -1}
      class="cb-tone-tile"
      class:selected
      class:span-2={i === 4}
      onclick={() => setMode(id)}
      onkeydown={(e) => arrows(e, i, (to) => setMode(modes[to][0]))}
    >
      <div class="tile-top">
        <span class="tile-icon">
          <ToneIcon mode={id} />
        </span>
        <span class="tile-badge" class:visible={selected}>ACTIVE</span>
      </div>
      <div class="tile-body">
        <div class="cb-tile-title">{name}</div>
        <div class="cb-tile-sub">{about}</div>
      </div>
    </button>
  {/each}
</div>

<div class="tone-caption">
  <span>Heard above 100%.</span>
  <span class="device-cap">All of this is for {deviceName()}.</span>
</div>

<div class="cb-card">
  <Switch
    name="Night mode"
    about="Loud scenes softer, quiet ones clearer"
    on={app.night}
    change={setNight}
  />
</div>

<div class="bottom-grid">
  <div class="cb-card tool-card">
    <div class="tool-head">
      <div class="tool-title">Headphones</div>
      <div class="tool-sub" title={app.tuning?.name}>
        {app.tuning?.name ?? (app.guess ? `${app.guess.name}?` : "AutoEq targets")}
      </div>
    </div>
    <button type="button" class="cb-action-link tool-btn" onclick={() => onOpenSheet("headphones")}>
      {app.tuning ? "Change" : "Find yours"}
    </button>
  </div>

  <div class="cb-card tool-card">
    <div class="eq-head">
      <div class="tool-head">
        <div class="tool-title">Equalizer</div>
        <div class="tool-sub">{curveIsOn ? "Custom curve" : hasCurve ? "Turned off" : "Flat response"}</div>
      </div>
      <svg class="eq-spark" width="44" height="18" viewBox="0 0 44 18" fill="none" aria-hidden="true">
        <line
          x1="2"
          y1="9"
          x2="42"
          y2="9"
          stroke="currentColor"
          stroke-opacity="0.22"
          stroke-dasharray="2 2"
        />
        <path
          d={sparkline}
          stroke={curveIsOn ? "#FF8A00" : "currentColor"}
          stroke-width="1.9"
          stroke-linecap="round"
        />
      </svg>
    </div>
    <button type="button" class="cb-action-link tool-btn" onclick={() => onOpenSheet("eq")}>
      Draw a curve
    </button>
  </div>
</div>

<style>
  .cb-tone-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  .cb-tone-tile {
    text-align: left;
    padding: 10px 11px;
    border-radius: 13px;
    background: var(--cb-card);
    border: 1.5px solid var(--cb-border);
    box-shadow: var(--cb-card-shadow);
    display: flex;
    flex-direction: column;
    min-height: 76px;
    transition: all 0.14s ease;
  }
  .cb-tone-tile:hover {
    border-color: var(--cb-border-strong);
  }
  .cb-tone-tile.selected {
    background: var(--cb-active-tile);
    border-color: var(--cb-active-tile);
    color: var(--cb-active-tile-text);
  }
  .cb-tone-tile.selected .cb-tile-sub {
    color: var(--cb-active-tile-sub);
  }
  .cb-tone-tile.span-2 {
    grid-column: span 2;
    min-height: auto;
    flex-direction: row;
    align-items: center;
    gap: 10px;
  }
  /* Icon, text and badge in one line. */
  .cb-tone-tile.span-2 .tile-top {
    display: contents;
  }
  .cb-tone-tile.span-2 .tile-body {
    flex: 1;
    margin: 0;
  }
  .cb-tone-tile.span-2 .tile-badge {
    order: 1;
  }

  .tile-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
  }
  .tile-icon {
    color: var(--cb-muted);
    display: inline-flex;
  }
  .cb-tone-tile.selected .tile-icon {
    color: var(--cb-active-accent);
  }
  .tile-badge {
    font-size: 9.5px;
    font-weight: 800;
    letter-spacing: 0.04em;
    opacity: 0;
    color: var(--cb-active-accent);
  }
  .tile-badge.visible {
    opacity: 1;
  }

  .tile-body {
    margin-top: 6px;
  }
  .cb-tile-title {
    font-size: 12.5px;
    font-weight: 700;
  }
  .cb-tile-sub {
    font-size: 10.5px;
    color: var(--cb-muted);
    line-height: 1.3;
    margin-top: 2px;
  }

  .tone-caption {
    font-size: 11px;
    color: var(--cb-muted);
    padding: 0 3px;
    display: flex;
    justify-content: space-between;
    gap: 8px;
    white-space: nowrap;
  }
  .device-cap {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .bottom-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-top: auto;
  }
  .tool-card {
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 8px;
  }
  .eq-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  .eq-spark {
    color: var(--cb-muted);
    flex-shrink: 0;
  }
  .tool-head {
    min-width: 0;
  }
  .tool-title {
    font-size: 12.5px;
    font-weight: 700;
  }
  .tool-sub {
    font-size: 10.5px;
    color: var(--cb-muted);
    margin-top: 2px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tool-btn {
    width: 100%;
  }
</style>
