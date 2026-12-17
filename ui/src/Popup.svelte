<!-- What a click on the tray icon opens. -->
<script lang="ts">
  import { app, deviceName, fitPopup, openWindow, reading, readingStyle, reset, setMuted, setNight, solve } from "./lib/app.svelte.ts";
  import Slider from "./lib/Slider.svelte";
  import Switch from "./lib/Switch.svelte";

  let height = $state(0);
  $effect(() => {
    if (height) void fitPopup(height);
  });
</script>

<div bind:offsetHeight={height}>
<Slider across>
  {#snippet children()}
    <span class="number" style:font-variation-settings={readingStyle()} aria-hidden="true">{reading()}</span>
  {/snippet}
</Slider>

<p>{app.status.ok ? deviceName() : app.status.text}</p>
<div class="rows">
  {#if app.status.fix}
    <button onclick={solve}>{app.status.fix}</button>
  {/if}
  <button onclick={reset}>Back to 100%</button>
  <Switch name="Mute" on={app.muted} change={setMuted} />
  <Switch name="Night mode" on={app.night} change={setNight} />
  <button onclick={openWindow}>Open app</button>
</div>
</div>

<style>
  div > :global(.slider) {
    height: 76px;
  }
  .number {
    position: absolute;
    left: 12px;
    top: 50%;
    transform: translateY(-50%);
    font-size: 54px;
    line-height: 1;
    letter-spacing: -0.02em;
    white-space: nowrap;
  }
  p {
    margin: 0;
    padding: 9px 14px 7px;
    font-weight: 650;
    border-bottom: 1px solid var(--ink);
  }
  .rows {
    display: grid;
  }
  .rows > button {
    padding: 9px 14px 11px;
    font-weight: 550;
  }
  .rows > button:hover {
    background: var(--normal);
  }
</style>
