<script lang="ts">
  import { app, findHeadphones, setTuning } from "./lib/app.svelte.ts";
  import type { Headphone } from "./lib/backend.ts";
  import Compare from "./lib/Compare.svelte";

  let { back }: { back: () => void } = $props();
  let query = $state("");
  let found = $state<Headphone[]>([]);

  $effect(() => {
    const asked = query;
    void findHeadphones(asked).then((answer) => {
      // An older answer may arrive after a newer one.
      if (asked === query) found = answer;
    });
  });

  async function use(h: Headphone) {
    await setTuning(h.id);
    query = "";
  }
</script>

<main>
  <button class="back" onclick={back}>Back</button>
  <h1>Headphones</h1>

  {#if app.tuning}
    <div class="now">
      <div>
        <strong>{app.tuning.name}</strong>
        <small>Measured by {app.tuning.by}</small>
      </div>
      <button class="action" onclick={() => setTuning(null)}>Remove</button>
    </div>
  {:else if app.guess}
    <div class="now">
      <div>
        <strong>{app.guess.name}?</strong>
        <small>Measured by {app.guess.by}</small>
      </div>
      <button class="action" onclick={() => use(app.guess!)}>Use this</button>
    </div>
  {:else}
    <p>Most headphones color the sound. Find yours, and that gets evened out.</p>
  {/if}

  <input
    type="search"
    bind:value={query}
    placeholder="Search 8,850 measurements"
    aria-label="Search headphones"
    spellcheck="false"
  />

  <div class="list">
    {#each found as h (h.id)}
      <button class="found" onclick={() => use(h)}>
        <span>{h.name}</span>
        <small>{h.by}, {h.form}</small>
      </button>
    {:else}
      {#if query.trim()}
        <p>Nothing under that name. Try the model only, like "770NC".</p>
      {:else}
        <p>From the AutoEq project, measured by volunteers. Nothing is looked up online.</p>
      {/if}
    {/each}
  </div>
</main>
{#if app.tuning}<Compare />{/if}

<style>
  main {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .back,
  .action {
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .back {
    align-self: flex-start;
    padding: 10px 14px 2px;
    font-size: 13px;
  }
  h1 {
    margin: 0 14px 8px;
    font-size: 26px;
    line-height: 1.15;
    font-weight: 400;
    font-variation-settings: "wdth" 112, "wght" 780;
  }
  .now {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 9px 14px;
    background: var(--ink);
    color: var(--ground);
  }
  .now > div {
    display: grid;
    min-width: 0;
  }
  .now :focus-visible {
    outline-color: var(--ground);
    outline-offset: 3px;
  }
  .action {
    flex: none;
    font-weight: 650;
  }
  small {
    font-size: 12px;
  }
  p {
    margin: 4px 14px 10px;
    font-size: 13px;
  }
  input {
    margin: 0;
    padding: 11px 14px;
    border: 0;
    border-block: 1px solid var(--ink);
    border-radius: 0;
    background: none;
    color: inherit;
    font: inherit;
    font-size: 15px;
    appearance: none;
  }
  input::placeholder {
    color: inherit;
    opacity: 0.75;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .list p {
    margin-top: 12px;
  }
  .found {
    display: grid;
    width: 100%;
    padding: 7px 14px;
  }
  .found:hover {
    background: var(--normal);
  }
</style>
