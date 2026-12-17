<script lang="ts">
  import { app, findHeadphones, setTuning } from "./lib/app.svelte.ts";
  import type { Headphone } from "./lib/backend.ts";
  import Compare from "./lib/Compare.svelte";

  let { back }: { back: () => void } = $props();
  let query = $state("");
  let found = $state<Headphone[]>([]);
  let searchEl: HTMLInputElement | undefined = $state();

  $effect(() => {
    searchEl?.focus();
  });

  $effect(() => {
    const asked = query;
    void findHeadphones(asked).then((answer) => {
      if (asked === query) found = answer;
    });
  });

  async function use(h: Headphone) {
    await setTuning(h.id);
    query = "";
  }
</script>

<div class="cb-sheet" role="dialog" aria-modal="true" aria-label="Find your headphones">
  <div class="sheet-head">
    <span class="sheet-title">Find your headphones</span>
    <button type="button" class="cb-chip-btn is-boost done-btn" onclick={back}>Done</button>
  </div>

  {#if app.tuning}
    <div class="now-card active">
      <div class="now-meta">
        <div class="now-name" title={app.tuning.name}>{app.tuning.name}</div>
        <div class="now-sub">Measured by {app.tuning.by}</div>
      </div>
      <button type="button" class="cb-chip-btn action-btn" onclick={() => setTuning(null)}>
        Remove
      </button>
    </div>
  {:else if app.guess}
    <div class="now-card">
      <div class="now-meta">
        <div class="now-name">{app.guess.name}?</div>
        <div class="now-sub">Measured by {app.guess.by}</div>
      </div>
      <button type="button" class="cb-chip-btn is-boost action-btn" onclick={() => use(app.guess!)}>
        Use this
      </button>
    </div>
  {:else}
    <p class="intro">Most headphones color the sound. Find yours, and that gets evened out.</p>
  {/if}

  <input
    bind:this={searchEl}
    class="cb-search-input"
    type="search"
    bind:value={query}
    placeholder="Search model (Sony, AirPods, HD 600)"
    aria-label="Search headphones"
    spellcheck="false"
  />

  <div class="list">
    {#each found as h (h.id)}
      {@const isCurrent = app.tuning?.name === h.name && app.tuning.by === h.by}
      <button
        type="button"
        class="cb-tone-tile hp-item"
        class:selected={isCurrent}
        onclick={() => use(h)}
      >
        <div class="hp-meta">
          <div class="hp-name">{h.name}</div>
          <div class="cb-tile-sub">{h.by}, {h.form}</div>
        </div>
        {#if isCurrent}
          <span class="hp-check">✓</span>
        {/if}
      </button>
    {:else}
      <p class="empty-msg">
        {#if query.trim()}
          Nothing under that name. Try the model only, like "770NC".
        {:else}
          8,850 measurements by volunteers of the AutoEq project. Nothing is looked up online.
        {/if}
      </p>
    {/each}
  </div>

  {#if app.tuning}
    <Compare />
  {/if}
</div>

<style>
  .sheet-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .sheet-title {
    font-size: 14px;
    font-weight: 700;
  }
  .done-btn {
    height: 26px;
    padding: 0 10px;
  }

  .now-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 12px;
    border-radius: 12px;
    background: var(--cb-card-2);
    border: 1px solid var(--cb-border);
  }
  .now-card.active {
    background: var(--cb-active-tile);
    border-color: var(--cb-active-tile);
    color: var(--cb-active-tile-text);
  }
  .now-card.active .now-sub {
    color: var(--cb-active-tile-sub);
  }
  .now-meta {
    min-width: 0;
  }
  .now-name {
    font-size: 12.5px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .now-sub {
    font-size: 10.5px;
    color: var(--cb-muted);
    margin-top: 1px;
  }
  .action-btn {
    height: 26px;
    padding: 0 10px;
    flex-shrink: 0;
  }

  .intro {
    font-size: 11.5px;
    color: var(--cb-muted);
    line-height: 1.4;
  }

  .list {
    display: flex;
    flex-direction: column;
    gap: 5px;
    max-height: 250px;
    overflow-y: auto;
    /* Room for the outline of the one that has the keyboard. */
    margin: -4px;
    padding: 4px;
  }
  .hp-item {
    width: 100%;
    text-align: left;
    border-radius: 11px;
    background: var(--cb-card-2);
    border: 1px solid var(--cb-border);
    padding: 9px 11px;
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    transition: border-color 0.14s ease, background 0.14s ease;
  }
  .hp-item:hover {
    border-color: var(--cb-border-strong);
  }
  .hp-item.selected {
    background: var(--cb-active-tile);
    border-color: var(--cb-active-tile);
    color: var(--cb-active-tile-text);
  }
  .hp-item.selected .cb-tile-sub {
    color: var(--cb-active-tile-sub);
  }
  .hp-meta {
    min-width: 0;
  }
  .hp-name {
    font-size: 12.5px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cb-tile-sub {
    font-size: 10.5px;
    color: var(--cb-muted);
    margin-top: 1px;
  }
  .hp-check {
    font-size: 11px;
    font-weight: 800;
    color: var(--cb-active-accent);
    flex-shrink: 0;
  }
  .empty-msg {
    font-size: 11.5px;
    color: var(--cb-muted);
    line-height: 1.45;
    padding: 6px 2px;
  }
</style>
