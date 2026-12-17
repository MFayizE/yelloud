<script lang="ts">
  import Equalizer from "./Equalizer.svelte";
  import Headphones from "./Headphones.svelte";
  import { app, deviceName, MODES, setMode, setNight } from "./lib/app.svelte.ts";
  import type { Mode } from "./lib/backend.ts";
  import Switch from "./lib/Switch.svelte";

  const modes = Object.entries(MODES) as [Mode, (typeof MODES)[Mode]][];
  let inside = $state<"equalizer" | "headphones" | null>(null);
  const back = () => (inside = null);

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

{#if inside === "equalizer"}
  <Equalizer {back} />
{:else if inside === "headphones"}
  <Headphones {back} />
{:else}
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
          {#if app.mode === id}<span class="about">{about}</span>{/if}
        </button>
      {/each}
    </div>
    <p>Heard above 100%.</p>

    <Switch
      name="Night mode"
      about="Loud scenes softer, quiet ones clearer"
      on={app.night}
      change={setNight}
    />
    <button class="inside" onclick={() => (inside = "headphones")}>
      <b>Headphones</b>
      <span>{app.tuning?.name ?? (app.guess ? `${app.guess.name}?` : "Find yours")}</span>
    </button>
    <button class="inside" onclick={() => (inside = "equalizer")}>
      <b>Equalizer</b>
      <span>{app.equalizer.on ? "On" : "Draw a curve"}</span>
    </button>
    <p>All of this is for {deviceName()}.</p>
  </main>
{/if}

<style>
  main {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  [role="radio"] {
    display: grid;
    width: 100%;
    padding: 6px 14px 5px;
  }
  .name {
    font-size: 21px;
    line-height: 1.2;
    font-variation-settings: "wdth" 84, "wght" 380;
  }
  .about {
    font-size: 13px;
  }
  [aria-checked="true"] {
    padding-block: 9px 8px;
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
  [role="radio"]:not([aria-checked="true"]):hover,
  .inside:hover {
    background: var(--normal);
  }
  .inside {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 14px;
    width: 100%;
    padding: 10px 14px;
  }
  .inside b {
    font-weight: 550;
  }
  .inside span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  p {
    margin: 6px 14px 10px;
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
