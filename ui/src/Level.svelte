<script lang="ts">
  import {
    app,
    deviceName,
    isReset,
    MODES,
    reading,
    readingStyle,
    reset,
    setLevel,
    setMuted,
  } from "./lib/app.svelte.ts";
  import { MARKS, position } from "./lib/scale.ts";
  import Slider from "./lib/Slider.svelte";

  const news = $derived(
    !app.status.ok
      ? ""
      : app.hearing.eased_db < 0
        ? `Turned down ${-app.hearing.eased_db} dB for your ears`
        : app.status.text,
  );
</script>

<Slider
  label="Volume"
  level={app.level}
  muted={app.muted}
  set={setLevel}
  {reset}
  toggleMute={() => setMuted(!app.muted)}
>
  {#snippet children(copy)}
    <header>
      <strong>{deviceName()}</strong>
      <span>{app.level > 100 ? MODES[app.mode].name : "As recorded"}{app.night ? ", night mode" : ""}</span>
      <span>{news}</span>
    </header>

    <div class="number" style:font-variation-settings={readingStyle()} aria-hidden="true">
      {reading()}
    </div>

    {#each MARKS as mark (mark)}
      <button
        class="mark"
        class:full={mark === 100}
        style:bottom="{position(mark) * 100}%"
        tabindex={copy ? -1 : 0}
        aria-label="Set volume to {mark} percent"
        onpointerdown={(e) => e.stopPropagation()}
        onclick={() => setLevel(mark)}>{mark}</button
      >
    {/each}

    {#if !isReset() && !copy}
      <button class="reset" onpointerdown={(e) => e.stopPropagation()} onclick={reset}>Back to 100</button>
    {/if}
  {/snippet}
</Slider>

<style>
  header {
    position: absolute;
    top: 10px;
    left: 14px;
    right: 52px;
    display: grid;
  }
  strong {
    font-weight: 650;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .number {
    --size: min(34vw, 22vh);
    position: absolute;
    left: 10px;
    /* Hangs from the level, rests on the floor, and stays clear of the text at the top. */
    bottom: clamp(
      6px,
      calc(var(--edge) - var(--size) * 0.86),
      calc(100% - var(--size) * 0.86 - 72px)
    );
    font-size: var(--size);
    line-height: 0.86;
    letter-spacing: -0.02em;
    white-space: nowrap;
  }
  .mark {
    position: absolute;
    right: 0;
    width: 48px;
    height: 24px;
    padding: 6px 14px 0 0;
    font-size: 12px;
    line-height: 18px;
    text-align: right;
  }
  .mark:hover {
    font-weight: 700;
  }
  .full {
    font-weight: 700;
  }
  .reset {
    position: absolute;
    right: 0;
    bottom: 0;
    padding: 10px 14px;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .reset:hover {
    font-weight: 550;
  }
  /* There is no room above the highest one. */
  .mark:first-of-type {
    transform: translateY(100%);
  }
</style>
