<script lang="ts">
  import Level from "./Level.svelte";
  import { app, hintSeen, isReset, reset, solve } from "./lib/app.svelte.ts";
  import Settings from "./Settings.svelte";
  import Tone from "./Tone.svelte";

  const PAGES = { Level, Tone, Settings };
  let page = $state<keyof typeof PAGES>("Level");
  const Page = $derived(PAGES[page]);
</script>

<Page />

{#if !app.status.ok}
  <div class="note" role="alert">
    <span>{app.status.text}</span>
    {#if app.status.fix}<button onclick={solve}>{app.status.fix}</button>{/if}
  </div>
{:else if app.show_hint}
  <div class="note">
    <span>Close this window any time: the app keeps running next to the clock. No icon there? Drag it out of the ^ menu.</span>
    <button onclick={hintSeen}>Got it</button>
  </div>
{/if}

<nav>
  {#each Object.keys(PAGES) as name (name)}
    <button
      aria-current={page === name ? "page" : undefined}
      onclick={() => (page = name as keyof typeof PAGES)}>{name}</button
    >
  {/each}
  {#if page === "Level"}
    <button class="reset" class:unneeded={isReset()} onclick={reset}>Back to 100</button>
  {/if}
</nav>

<style>
  :global(body > .slider) {
    flex: 1;
    min-height: 0;
  }
  nav {
    display: flex;
    padding: 0 2px;
    border-top: 1px solid var(--ink);
  }
  nav button {
    padding: 10px 12px 11px;
    line-height: 1.2;
  }
  nav .reset {
    margin-left: auto;
    padding-left: 0;
    white-space: nowrap;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  /* Keeps its place, so it does not jump into reach while the level moves. */
  .unneeded {
    visibility: hidden;
  }
  nav button:hover {
    font-weight: 550;
  }
  [aria-current] {
    font-weight: 750;
  }
  .note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding: 10px 14px;
    background: var(--ink);
    color: var(--ground);
    font-size: 13px;
  }
  .note button {
    flex: none;
    font-weight: 650;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .note button:focus-visible {
    outline-color: var(--ground);
    outline-offset: 3px;
  }
</style>
