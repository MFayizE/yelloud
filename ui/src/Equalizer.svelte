<script lang="ts">
  import { app, deviceName, dropCurve, keepCurve, setEqualizer } from "./lib/app.svelte.ts";
  import Compare from "./lib/Compare.svelte";
  import { bandsThrough, POINTS, pointsOf, RANGE, response, type Band } from "./lib/curve.ts";
  import Switch from "./lib/Switch.svelte";

  let { back }: { back: () => void } = $props();

  const uid = $props.id();
  const heightsOf = (bands: Band[]) => (bands.length ? pointsOf(bands) : POINTS.map(() => 0));
  const same = (a: Band[], b: Band[]) => JSON.stringify(a) === JSON.stringify(b);

  let heights = $state(heightsOf(app.equalizer.bands));
  let name = $state("");
  const flat = $derived(heights.every((h) => Math.abs(h) < 0.05));
  const known = $derived(app.curves.some((c) => same(c.bands, app.equalizer.bands)));

  const W = 312;
  const H = 165;
  const padX = 14;
  const padY = 16;
  const iw = W - padX * 2;
  const ih = H - padY * 2;

  const xOf = (hz: number) => padX + (Math.log(hz / 20) / Math.log(1000)) * iw;
  const hzAt = (x: number) => 20 * 1000 ** (Math.max(0, Math.min(1, (x - padX) / iw)));
  const yOf = (db: number) => padY + ((RANGE - db) / (RANGE * 2)) * ih;
  const dbAt = (y: number) =>
    Math.max(-RANGE, Math.min(RANGE, RANGE - ((y - padY) / ih) * (RANGE * 2)));

  const line = $derived.by(() => {
    const steps = Array.from({ length: 101 }, (_, i) => padX + (i / 100) * iw);
    return steps
      .map((x) => `${x.toFixed(1)},${yOf(response(app.equalizer.bands, hzAt(x))).toFixed(1)}`)
      .join(" L");
  });

  const read = (hz: number) => (hz < 1000 ? `${hz}` : `${hz / 1000}k`);
  const readAria = (hz: number) => (hz < 1000 ? `${hz} Hz` : `${hz / 1000} kHz`);

  function apply() {
    setEqualizer({ on: true, bands: bandsThrough(heights) });
  }

  let pen: { x: number; y: number } | null = null;
  function at(e: PointerEvent) {
    const r = (e.currentTarget as Element).getBoundingClientRect();
    return {
      x: ((e.clientX - r.left) / r.width) * W,
      y: ((e.clientY - r.top) / r.height) * H,
    };
  }

  function draw(to: { x: number; y: number }) {
    const from = pen ?? to;
    const [left, right] = from.x < to.x ? [from, to] : [to, from];
    const reach = iw / POINTS.length / 2;
    POINTS.forEach((hz, i) => {
      const x = xOf(hz);
      if (x < left.x - reach || x > right.x + reach) return;
      const t =
        right.x === left.x ? 1 : Math.max(0, Math.min(1, (x - left.x) / (right.x - left.x)));
      heights[i] = dbAt(left.y + (right.y - left.y) * t);
    });
    pen = to;
    apply();
  }

  function press(e: KeyboardEvent, i: number) {
    const by = { ArrowUp: 0.5, ArrowDown: -0.5, PageUp: 3, PageDown: -3 }[e.key];
    if (e.key === "Home") heights[i] = 0;
    else if (by)
      heights[i] = Math.max(-RANGE, Math.min(RANGE, Math.round((heights[i] + by) * 2) / 2));
    else return;
    e.preventDefault();
    apply();
  }

  function use(bands: Band[]) {
    heights = heightsOf(bands);
    setEqualizer({ on: true, bands });
  }

  function keep(e: SubmitEvent) {
    e.preventDefault();
    if (name.trim()) void keepCurve(name.trim());
    name = "";
  }
</script>

<div class="cb-sheet" role="dialog" aria-modal="true" aria-label="Equalizer" tabindex="-1" {@attach (el) => el.focus()}>
  <div class="sheet-head">
    <div>
      <div class="sheet-title">Equalizer · Draw a curve</div>
      <div class="sheet-sub">Click or drag across bands (−12 to +12 dB)</div>
    </div>
    <button type="button" class="cb-chip-btn is-boost done-btn" onclick={back}>Done</button>
  </div>

  <Switch
    name="Enable equalizer"
    about={flat ? "Draw a curve below" : "Heard at every level"}
    on={app.equalizer.on}
    change={(on) => setEqualizer({ on, bands: bandsThrough(heights) })}
  />

  <div class="cb-eq-canvas-wrap">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <svg
      viewBox="0 0 {W} {H}"
      class:off={!app.equalizer.on}
      onpointerdown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        pen = null;
        draw(at(e));
      }}
      onpointermove={(e) => pen && draw(at(e))}
      onpointerup={() => (pen = null)}
      onpointercancel={() => (pen = null)}
    >
      <defs>
        <linearGradient id="{uid}-grad" x1="10%" y1="5%" x2="90%" y2="95%">
          <stop offset="0%" stop-color="#FFD400" />
          <stop offset="100%" stop-color="#FF8A00" />
        </linearGradient>
      </defs>

      <line x1={padX} y1={padY} x2={W - padX} y2={padY} stroke="currentColor" stroke-opacity="0.09" />
      <line
        x1={padX}
        y1={H / 2}
        x2={W - padX}
        y2={H / 2}
        stroke="currentColor"
        stroke-opacity="0.28"
        stroke-dasharray="3 3"
      />
      <line
        x1={padX}
        y1={H - padY}
        x2={W - padX}
        y2={H - padY}
        stroke="currentColor"
        stroke-opacity="0.09"
      />

      <path class="curve" d="M{line}" stroke="url(#{uid}-grad)" />

      {#each POINTS as hz, i (hz)}
        <circle
          cx={xOf(hz).toFixed(1)}
          cy={yOf(heights[i]).toFixed(1)}
          r="4.2"
          role="slider"
          tabindex="0"
          aria-label={readAria(hz)}
          aria-valuemin={-RANGE}
          aria-valuemax={RANGE}
          aria-valuenow={Math.round(heights[i] * 10) / 10}
          aria-valuetext="{heights[i].toFixed(1)} dB"
          onkeydown={(e) => press(e, i)}
        />
        <text
          x={xOf(hz).toFixed(1)}
          y={H - 2}
          text-anchor="middle"
          fill="var(--cb-muted)"
          font-family="var(--font-mono)"
          font-size="8.5"
        >
          {read(hz)}
        </text>
      {/each}
    </svg>
  </div>

  <div class="eq-footer-row">
    <span class="device-lbl">For {deviceName()}</span>
    <button
      type="button"
      class="cb-chip-btn flat-btn"
      disabled={flat}
      onclick={() => use(bandsThrough(POINTS.map(() => 0)))}
    >
      Reset flat
    </button>
  </div>

  {#if app.curves.length > 0}
    <div class="curves-row">
      {#each app.curves as c (c.name)}
        <span class="saved-pill" class:active={same(c.bands, app.equalizer.bands)}>
          <button type="button" class="saved-name" onclick={() => use(c.bands)}>{c.name}</button>
          <button
            type="button"
            class="saved-drop"
            aria-label="Delete {c.name}"
            onclick={() => dropCurve(c.name)}
          >
            ×
          </button>
        </span>
      {/each}
    </div>
  {/if}

  {#if !flat && !known}
    <form class="save-form" onsubmit={keep}>
      <input
        class="cb-search-input"
        bind:value={name}
        maxlength="40"
        placeholder="Name this curve to keep it..."
        aria-label="Name of the curve"
      />
      <button type="submit" class="cb-chip-btn is-boost" disabled={!name.trim()}>Keep</button>
    </form>
  {/if}

  <Compare />
</div>

<style>
  .sheet-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .sheet-title {
    font-size: 14px;
    font-weight: 700;
  }
  .sheet-sub {
    font-size: 11px;
    color: var(--cb-muted);
    margin-top: 1px;
  }
  .done-btn {
    height: 26px;
    padding: 0 10px;
    flex-shrink: 0;
  }

  .cb-eq-canvas-wrap {
    background: var(--cb-track);
    border: 1px solid var(--cb-border);
    border-radius: 14px;
    padding: 10px 8px 6px;
    touch-action: none;
    cursor: crosshair;
  }

  svg {
    width: 100%;
    height: auto;
    display: block;
    overflow: visible;
  }
  .curve {
    fill: none;
    stroke-width: 2.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .off .curve {
    opacity: 0.4;
    stroke-width: 1.6;
  }
  circle {
    fill: #ffffff;
    stroke: #ff8a00;
    stroke-width: 2;
    cursor: grab;
  }
  circle:focus-visible {
    outline: none;
    fill: #ffd400;
    r: 6;
  }

  .eq-footer-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .device-lbl {
    font-size: 11px;
    color: var(--cb-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .flat-btn {
    height: 28px;
    padding: 0 11px;
    flex-shrink: 0;
  }

  .curves-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .saved-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    background: var(--cb-chip-bg);
    border-radius: 8px;
    padding: 3px 8px;
    font-size: 11.5px;
    font-weight: 600;
  }
  .saved-pill.active {
    background: var(--cb-active-tile);
    color: var(--cb-active-tile-text);
  }
  .saved-drop {
    opacity: 0.7;
    padding: 0 2px;
    font-weight: 700;
  }
  .saved-drop:hover {
    opacity: 1;
  }

  .save-form {
    display: flex;
    gap: 6px;
  }
  .save-form .cb-search-input {
    flex: 1;
    height: 32px;
  }
</style>
