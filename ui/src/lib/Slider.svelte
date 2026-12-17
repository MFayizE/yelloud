<!-- A level as a surface to drag. Lies behind whatever is passed in, which is drawn a second time
     inside the loud part, in the color that can be read there. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { hold } from "./app.svelte.ts";
  import { levelAt, NORMAL, position, step } from "./scale.ts";

  interface Props {
    /** From left to right instead of from bottom to top. */
    across?: boolean;
    label: string;
    level: number;
    muted?: boolean;
    /** Which level this is, for `hold`. */
    id?: string;
    set: (level: number) => void;
    /** What a double click does. */
    reset: () => void;
    toggleMute?: () => void;
    /** The wheel changes the level. Not for sliders in a list, where it should scroll. */
    wheel?: boolean;
    children: Snippet<[boolean]>;
  }
  let {
    across = false,
    label,
    level,
    muted = false,
    id = "",
    set,
    reset,
    toggleMute,
    wheel = true,
    children,
  }: Props = $props();

  let width = $state(0);
  let height = $state(0);
  let grip: { at: number; from: number } | null = null;

  const edge = $derived(position(level));
  const along = (e: PointerEvent) => (across ? e.clientX / width : -e.clientY / height);

  function grab(e: PointerEvent & { currentTarget: HTMLElement }) {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    grip = { at: along(e), from: edge };
    hold(id);
  }

  // The level moves with the hand, from where it is. A click alone changes nothing: in a window
  // that is one big slider, it could otherwise blast someone's ears.
  function drag(e: PointerEvent) {
    if (!grip) return;
    const next = levelAt(grip.from + along(e) - grip.at);
    if (next !== level) set(next);
  }

  function release() {
    grip = null;
    hold(null);
  }

  function doubleClick(e: MouseEvent) {
    if (!(e.target as Element).closest("button")) reset();
  }

  function scroll(e: WheelEvent) {
    if (!wheel) return;
    e.preventDefault();
    if (e.deltaY) set(step(level, (e.deltaY < 0 ? 1 : -1) * (e.ctrlKey ? 1 : 5)));
  }

  function press(e: KeyboardEvent) {
    const small = e.ctrlKey || e.shiftKey ? 1 : 5;
    const steps: Record<string, number> = {
      ArrowUp: small,
      ArrowRight: small,
      ArrowDown: -small,
      ArrowLeft: -small,
      PageUp: 25,
      PageDown: -25,
      Home: -Infinity,
      End: Infinity,
    };
    if (toggleMute && (e.key === "m" || e.key === "M")) toggleMute();
    else if (!(e.key in steps)) return;
    else set(e.key === "End" ? 500 : e.key === "Home" ? 0 : step(level, steps[e.key]));
    e.preventDefault();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="slider"
  class:across
  class:muted
  style:--edge="{edge * 100}%"
  style:--normal-end="{NORMAL * 100}%"
  style:--w="{width}px"
  style:--h="{height}px"
  bind:clientWidth={width}
  bind:clientHeight={height}
  onpointerdown={grab}
  onpointermove={drag}
  onpointerup={release}
  onpointercancel={release}
  ondblclick={doubleClick}
  onwheel={scroll}
>
  <div
    class="handle"
    role="slider"
    tabindex="0"
    aria-label={label}
    aria-orientation={across ? "horizontal" : "vertical"}
    aria-valuemin="0"
    aria-valuemax="500"
    aria-valuenow={level}
    aria-valuetext={muted ? `Muted, set to ${level} percent` : `${level} percent`}
    onkeydown={press}
  ></div>
  <div class="normal"></div>
  <div class="edge"></div>
  <div class="face">{@render children(false)}</div>
  <div class="loud" aria-hidden="true" inert>
    <div class="face">{@render children(true)}</div>
  </div>
</div>

<style>
  .slider {
    position: relative;
    overflow: hidden;
    touch-action: none;
    cursor: ns-resize;
  }
  .across {
    cursor: ew-resize;
  }
  .handle {
    position: absolute;
    inset: 0;
    z-index: 3;
    pointer-events: none;
  }
  .normal,
  .loud {
    position: absolute;
    overflow: hidden;
  }
  .normal {
    inset: auto 0 0;
    height: min(var(--edge), var(--normal-end));
    background: var(--normal);
  }
  .loud {
    inset: auto 0 var(--normal-end);
    height: max(0px, var(--edge) - var(--normal-end));
    background: var(--loud);
    color: var(--on-loud);
    pointer-events: none;
    z-index: 2;
  }
  /* The same size and place as the face behind it, whatever the loud part covers. */
  .loud .face {
    inset: auto auto calc(var(--h) * -0.4) 0;
  }
  .face {
    position: absolute;
    left: 0;
    bottom: 0;
    width: var(--w);
    height: var(--h);
  }
  .across .normal {
    inset: 0 auto 0 0;
    width: min(var(--edge), var(--normal-end));
    height: auto;
  }
  .across .loud {
    inset: 0 auto 0 var(--normal-end);
    width: max(0px, var(--edge) - var(--normal-end));
    height: auto;
  }
  .across .loud .face {
    inset: 0 auto auto calc(var(--w) * -0.4);
  }
  /* Yellow on light grey is easy to miss for some eyes. This line is not. */
  .edge {
    position: absolute;
    /* Right on top of the level, and behind the text. */
    inset: auto 0 min(var(--edge), calc(100% - 2px));
    height: 2px;
    background: var(--ink);
    pointer-events: none;
  }
  .across .edge {
    inset: 0 auto 0 min(var(--edge), calc(100% - 2px));
    width: 2px;
    height: auto;
  }
  .muted .loud {
    background: var(--normal);
    color: var(--ink);
  }
  @media (forced-colors: active) {
    .normal,
    .loud {
      forced-color-adjust: none;
      background: Highlight;
      color: HighlightText;
    }
  }
</style>
