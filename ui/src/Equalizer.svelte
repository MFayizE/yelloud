<script lang="ts">
  import { app, dropCurve, keepCurve, setEqualizer } from "./lib/app.svelte.ts";
  import Compare from "./lib/Compare.svelte";
  import { bandsThrough, POINTS, pointsOf, RANGE, response, type Band } from "./lib/curve.ts";
  import Switch from "./lib/Switch.svelte";

  let { back }: { back: () => void } = $props();

  const heightsOf = (bands: Band[]) => (bands.length ? pointsOf(bands) : POINTS.map(() => 0));
  const same = (a: Band[], b: Band[]) => JSON.stringify(a) === JSON.stringify(b);

  let heights = $state(heightsOf(app.equalizer.bands));
  let name = $state("");
  const flat = $derived(heights.every((h) => Math.abs(h) < 0.05));
  const known = $derived(app.curves.some((c) => same(c.bands, app.equalizer.bands)));

  // The drawing is 300 wide, from 20 Hz to 20 kHz, with 12 dB up and down.
  const W = 300;
  const H = 190;
  const xOf = (hz: number) => (Math.log(hz / 20) / Math.log(1000)) * W;
  const hzAt = (x: number) => 20 * 1000 ** (x / W);
  const yOf = (db: number) => H / 2 - (db / (RANGE + 2)) * (H / 2);
  const dbAt = (y: number) =>
    Math.max(-RANGE, Math.min(RANGE, ((H / 2 - y) / (H / 2)) * (RANGE + 2)));

  const line = $derived.by(() => {
    const steps = Array.from({ length: 101 }, (_, i) => (i / 100) * W);
    return steps
      .map((x) => `${x},${yOf(response(app.equalizer.bands, hzAt(x))).toFixed(1)}`)
      .join(" L");
  });
  const read = (hz: number) => (hz < 1000 ? `${hz} Hz` : `${hz / 1000} kHz`);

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

  /** Moves every point the pen passed on its way from the last position. */
  function draw(to: { x: number; y: number }) {
    const from = pen ?? to;
    const [left, right] = from.x < to.x ? [from, to] : [to, from];
    const reach = W / POINTS.length / 2;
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

<main>
  <button class="back" onclick={back}>Back</button>
  <Switch
    name="Equalizer"
    about={flat ? "Draw a curve below" : "Heard at every level"}
    on={app.equalizer.on}
    change={(on) => setEqualizer({ on, bands: bandsThrough(heights) })}
  />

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
    <path class="fill" d="M0,{H} L{line} L{W},{H} Z" />
    <line x1="0" x2={W} y1={H / 2} y2={H / 2} />
    <path class="curve" d="M{line}" />
    {#each POINTS as hz, i (hz)}
      <circle
        cx={xOf(hz)}
        cy={yOf(heights[i])}
        r="4.5"
        role="slider"
        tabindex="0"
        aria-label={read(hz)}
        aria-valuemin={-RANGE}
        aria-valuemax={RANGE}
        aria-valuenow={Math.round(heights[i] * 10) / 10}
        aria-valuetext="{heights[i].toFixed(1)} dB"
        onkeydown={(e) => press(e, i)}
      />
    {/each}
  </svg>
  <div class="scale" aria-hidden="true"><span>Bass</span><span>Voices</span><span>Treble</span></div>

  <div class="curves">
    <button onclick={() => use(bandsThrough(POINTS.map(() => 0)))} disabled={flat}>Flat</button>
    {#each app.curves as c (c.name)}
      <span>
        <button class:current={same(c.bands, app.equalizer.bands)} onclick={() => use(c.bands)}
          >{c.name}</button
        >
        <button class="drop" aria-label="Delete {c.name}" onclick={() => dropCurve(c.name)}>×</button>
      </span>
    {/each}
  </div>
  {#if !flat && !known}
    <form onsubmit={keep}>
      <input
        bind:value={name}
        maxlength="40"
        placeholder="Name this curve to keep it"
        aria-label="Name of the curve"
      />
      <button disabled={!name.trim()}>Keep</button>
    </form>
  {/if}
</main>
<Compare />

<style>
  main {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
  }
  .back {
    align-self: flex-start;
    padding: 10px 14px 2px;
    font-size: 13px;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  svg {
    flex: none;
    display: block;
    width: 100%;
    border-block: 1px solid var(--ink);
    touch-action: none;
    cursor: crosshair;
  }
  .fill {
    fill: var(--normal);
  }
  line {
    stroke: var(--ink);
    stroke-width: 1;
    stroke-dasharray: 1 5;
  }
  .curve {
    fill: none;
    stroke: var(--ink);
    stroke-width: 2.5;
    stroke-linejoin: round;
  }
  .off .curve {
    stroke-width: 1;
  }
  circle {
    fill: var(--ground);
    stroke: var(--ink);
    stroke-width: 2;
  }
  circle:focus-visible {
    outline: none;
    fill: var(--ink);
    r: 7px;
  }
  .scale {
    display: flex;
    justify-content: space-between;
    padding: 4px 14px 0;
    font-size: 12px;
  }
  .curves {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 16px;
    padding: 12px 14px 8px;
  }
  .curves button {
    font-size: 17px;
    font-variation-settings: "wdth" 84, "wght" 400;
  }
  .curves button:hover:not(:disabled) {
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .curves .current,
  .curves button:disabled {
    font-variation-settings: "wdth" 108, "wght" 760;
    cursor: default;
  }
  .drop {
    padding: 0 4px;
  }
  form {
    display: flex;
    margin-top: auto;
    border-top: 1px solid var(--ink);
  }
  input {
    flex: 1;
    min-width: 0;
    padding: 10px 14px;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
  }
  input::placeholder {
    color: inherit;
    opacity: 0.75;
  }
  form button {
    padding: 10px 14px;
    font-weight: 650;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  form button:disabled {
    visibility: hidden;
  }
</style>
