<script lang="ts">
  import { app, deviceName, MODES, setMode, setNight } from "./lib/app.svelte.ts";
  import type { Mode } from "./lib/backend.ts";
  import Switch from "./lib/Switch.svelte";

  const modes = Object.entries(MODES) as [Mode, (typeof MODES)[Mode]][];

  function move(e: KeyboardEvent, i: number) {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!by) return;
    e.preventDefault();
    const to = (i + by + modes.length) % modes.length;
    void setMode(modes[to][0]);
    const list = (e.currentTarget as HTMLElement).parentElement!;
    (list.children[to] as HTMLElement).focus();
  }
</script>

<main>
  <div role="radiogroup" aria-label="Sound above 100 percent">
    {#each modes as [id, { name, about }], i (id)}
      <button
        role="radio"
        aria-checked={app.mode === id}
        tabindex={app.mode === id ? 0 : -1}
        onclick={() => setMode(id)}
        onkeydown={(e) => move(e, i)}
      >
        <span class="name">{name}</span>
        <span class="about">{about}</span>
      </button>
    {/each}
  </div>
  <p>For {deviceName()}. Heard above 100%.</p>
  <Switch name="Night mode" about="Loud scenes softer, quiet ones clearer" on={app.night} change={setNight} />
</main>

<style>
  main {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  button {
    display: grid;
    width: 100%;
    padding: 9px 14px 8px;
  }
  .name {
    font-size: 21px;
    line-height: 1.15;
    font-variation-settings: "wdth" 84, "wght" 380;
  }
  .about {
    font-size: 13px;
  }
  [aria-checked="true"] {
    background: var(--ink);
    color: var(--ground);
  }
  [aria-checked="true"] .name {
    font-variation-settings: "wdth" 112, "wght" 780;
  }
  [aria-checked="true"]:focus-visible {
    outline-color: var(--ground);
    outline-offset: -5px;
  }
  button:not([aria-checked="true"]):hover {
    background: var(--normal);
  }
  p {
    margin: 10px 14px 14px;
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
