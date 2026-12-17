<!-- One program and its level. Thin as long as it follows everything else. -->
<script lang="ts">
  import { app, reading, setAppLevel } from "./app.svelte.ts";
  import type { App } from "./backend.ts";
  import { voice } from "./scale.ts";
  import Slider from "./Slider.svelte";

  let { program }: { program: App } = $props();
  const level = $derived(program.own ? program.level : app.level);
</script>

<div class="row">
  <Slider
    across
    wheel={false}
    id={program.id}
    label="Volume of {program.name}"
    {level}
    set={(l) => setAppLevel(program.id, l)}
    reset={() => setAppLevel(program.id, null)}
  >
    {#snippet children(copy)}
      <div class="face">
        <div class="who">
          <span class:own={program.own}>{program.name}</span>
          {#if program.own}
            <button
              tabindex={copy ? -1 : 0}
              onpointerdown={(e) => e.stopPropagation()}
              onclick={() => setAppLevel(program.id, null)}>Follow the rest</button
            >
          {:else if program.playing}
            <small>Playing</small>
          {/if}
        </div>
        <span class="number" style:font-variation-settings={voice(program.own ? level : 0)} aria-hidden="true"
          >{reading(level, false)}</span
        >
      </div>
    {/snippet}
  </Slider>
</div>

<style>
  .row > :global(.slider) {
    height: 58px;
    border-bottom: 1px solid var(--ink);
  }
  .face {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    height: 100%;
    padding: 0 14px;
  }
  .who {
    display: grid;
    min-width: 0;
    justify-items: start;
  }
  .who span {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .own {
    font-weight: 650;
  }
  small,
  button {
    font-size: 12px;
  }
  button {
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .number {
    font-size: 34px;
    line-height: 1;
    letter-spacing: -0.01em;
  }
</style>
