<!-- Ceramic Bento liquid pill slider: vertical capsule or horizontal pill track. -->
<script lang="ts">
  import { hold } from "./app.svelte.ts";
  import { levelAt, position, step } from "./scale.ts";

  interface Props {
    across?: boolean;
    label: string;
    level: number;
    muted?: boolean;
    bypass?: boolean;
    id?: string;
    height?: number;
    width?: number;
    thumbHeight?: number;
    thumbWidth?: number;
    wheel?: boolean;
    set: (level: number) => void;
    reset: () => void;
    toggleMute?: () => void;
  }

  let {
    across = false,
    label,
    level,
    muted = false,
    bypass = false,
    id = "",
    height,
    width,
    thumbHeight,
    thumbWidth,
    wheel = true,
    set,
    reset,
    toggleMute,
  }: Props = $props();

  let dragging = $state(false);
  let el: HTMLElement | undefined = $state();

  const effective = $derived(bypass ? 100 : muted ? 0 : level);
  const pct = $derived(position(effective) * 100);
  const basePct = $derived(Math.min(pct, 40));
  const boostPct = $derived(Math.max(0, pct - 40));

  function updateFromPointer(e: PointerEvent) {
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const rel = across
      ? (e.clientX - rect.left) / Math.max(1, rect.width)
      : 1 - (e.clientY - rect.top) / Math.max(1, rect.height);
    const next = levelAt(Math.max(0, Math.min(1, rel)));
    if (next !== effective) set(next);
  }

  function grab(e: PointerEvent & { currentTarget: HTMLElement }) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragging = true;
    hold(id);
    updateFromPointer(e);
  }

  function drag(e: PointerEvent) {
    if (!dragging) return;
    updateFromPointer(e);
  }

  function release() {
    if (!dragging) return;
    dragging = false;
    hold(null);
  }

  function onWheel(e: WheelEvent) {
    if (!wheel) return;
    e.preventDefault();
    if (!e.deltaY) return;
    const by = (e.deltaY < 0 ? 1 : -1) * (e.ctrlKey ? 1 : 10);
    set(step(level, by));
  }

  function onKeydown(e: KeyboardEvent) {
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
    if (toggleMute && (e.key === "m" || e.key === "M")) {
      toggleMute();
    } else if (e.key in steps) {
      set(e.key === "End" ? 500 : e.key === "Home" ? 0 : step(level, steps[e.key]));
    } else {
      return;
    }
    e.preventDefault();
  }
</script>

<div
  bind:this={el}
  class={across ? "cb-htrack" : "cb-vtrack"}
  style:height={across && height ? `${height}px` : undefined}
  style:width={!across && width ? `${width}px` : undefined}
  role="slider"
  tabindex="0"
  aria-label={label}
  aria-orientation={across ? "horizontal" : "vertical"}
  aria-valuemin={0}
  aria-valuemax={500}
  aria-valuenow={effective}
  aria-valuetext={bypass
    ? `Paused, set to ${level} percent`
    : muted
      ? `Muted, set to ${level} percent`
      : `${level} percent`}
  onpointerdown={grab}
  onpointermove={drag}
  onpointerup={release}
  onpointercancel={release}
  ondblclick={reset}
  onwheel={onWheel}
  onkeydown={onKeydown}
>
  {#if across}
    <div class="cb-hfill-base" style:width="{basePct}%"></div>
    <div class="cb-hfill-boost" style:width="{boostPct}%"></div>
    <div class="cb-hunity"></div>
    <div
      class="cb-hthumb"
      style:--at="{pct}%"
      style:height={thumbHeight ? `${thumbHeight}px` : undefined}
      style:width={thumbWidth ? `${thumbWidth}px` : undefined}
    ></div>
  {:else}
    <div class="cb-vfill-base" style:height="{basePct}%"></div>
    <div class="cb-vfill-boost" style:height="{boostPct}%"></div>
    <div class="cb-vunity"></div>
    <div class="cb-vthumb" style:--at="{pct}%"></div>
  {/if}
</div>

<style>
  .cb-vtrack {
    position: relative;
    width: 46px;
    height: 100%;
    min-height: 210px;
    border-radius: 999px;
    background: var(--cb-track);
    overflow: hidden;
    cursor: ns-resize;
    touch-action: none;
  }

  .cb-vfill-base {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    background: var(--cb-base-fill);
  }
  .cb-vfill-boost {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 40%;
    background: linear-gradient(to top, var(--cb-boost-1), var(--cb-boost-2));
  }
  .cb-vunity {
    position: absolute;
    left: 4px;
    right: 4px;
    bottom: 40%;
    height: 2px;
    border-radius: 2px;
    background: var(--cb-unity-line);
    z-index: 3;
    pointer-events: none;
  }
  .cb-vthumb {
    position: absolute;
    /* Stays in sight at both ends, where the track gets narrow. */
    bottom: clamp(9px, var(--at), calc(100% - 9px));
    left: 50%;
    width: 22px;
    height: 6px;
    border-radius: 999px;
    background: #ffffff;
    box-shadow: 0 1px 5px rgba(0, 0, 0, 0.35);
    transform: translate(-50%, 50%);
    z-index: 4;
    pointer-events: none;
  }

  .cb-htrack {
    position: relative;
    height: 28px;
    width: 100%;
    border-radius: 999px;
    background: var(--cb-track);
    overflow: hidden;
    cursor: ew-resize;
    touch-action: none;
    flex: none;
  }
  .cb-hfill-base {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    background: var(--cb-base-fill);
  }
  .cb-hfill-boost {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 40%;
    background: linear-gradient(90deg, var(--cb-boost-1), var(--cb-boost-2));
  }
  .cb-hunity {
    position: absolute;
    top: 4px;
    bottom: 4px;
    left: 40%;
    width: 2px;
    border-radius: 2px;
    background: var(--cb-unity-line);
    z-index: 3;
    pointer-events: none;
  }
  .cb-hthumb {
    position: absolute;
    left: clamp(8px, var(--at), calc(100% - 8px));
    top: 50%;
    width: 6px;
    height: 16px;
    border-radius: 999px;
    background: #ffffff;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.35);
    transform: translate(-50%, -50%);
    z-index: 4;
    pointer-events: none;
  }
</style>
