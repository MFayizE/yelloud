<script lang="ts">
  import { app, reading, readingStyle, reset, setLevel, setMuted } from "./lib/app.svelte.ts";
  import AppRow from "./lib/AppRow.svelte";
  import Slider from "./lib/Slider.svelte";

  const following = $derived(app.apps.every((a) => !a.own));
</script>

<main>
  <div class="all">
    <Slider
      across
      wheel={false}
      label="Volume of everything else"
      level={app.level}
      muted={app.muted}
      set={setLevel}
      {reset}
      toggleMute={() => setMuted(!app.muted)}
    >
      {#snippet children()}
        <div class="face">
          <strong>{following ? "Everything" : "Everything else"}</strong>
          <span class="number" style:font-variation-settings={readingStyle()} aria-hidden="true">{reading()}</span>
        </div>
      {/snippet}
    </Slider>
  </div>
  {#each app.apps as program (program.id)}
    <AppRow {program} />
  {/each}
  <p>
    {app.apps.length
      ? "Drag a program to give it a level of its own."
      : "Programs appear here once they play something."}
  </p>
</main>

<style>
  main {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .all > :global(.slider) {
    height: 76px;
    border-bottom: 1px solid var(--ink);
  }
  .face {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 100%;
    padding: 0 14px;
  }
  .number {
    font-size: 46px;
    line-height: 1;
    letter-spacing: -0.02em;
  }
  p {
    margin: 12px 14px;
    font-size: 13px;
  }
</style>
