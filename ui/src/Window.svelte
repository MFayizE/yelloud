<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { tick } from "svelte";
  import Apps from "./Apps.svelte";
  import Equalizer from "./Equalizer.svelte";
  import Headphones from "./Headphones.svelte";
  import Level from "./Level.svelte";
  import BrandMark from "./lib/BrandMark.svelte";
  import Problem from "./lib/Problem.svelte";
  import Update from "./lib/Update.svelte";
  import Settings from "./Settings.svelte";
  import Tone from "./Tone.svelte";

  const PAGES = ["Level", "Apps", "Tone", "Settings"] as const;
  type Page = (typeof PAGES)[number];

  let page = $state<Page>("Level");
  let sheet = $state<"headphones" | "eq" | null>(null);
  let body: HTMLElement | undefined = $state();

  function open(name: Page) {
    page = name;
    body?.scrollTo({ top: 0 });
  }

  /** What the keyboard goes back to when the sheet closes. */
  let opener: Element | null = null;
  function openSheet(which: "headphones" | "eq") {
    opener = document.activeElement;
    sheet = which;
  }
  async function closeSheet() {
    sheet = null;
    await tick();
    if (opener instanceof HTMLElement) opener.focus();
  }

  const win = "__TAURI_INTERNALS__" in window ? getCurrentWindow() : null;
  let maximized = $state(false);
  // Windows can do it too: by a double click on the title, the keyboard, or an edge of the screen.
  $effect(() => {
    const look = async () => (maximized = (await win?.isMaximized()) ?? false);
    void look();
    const listening = win?.onResized(look);
    return () => void listening?.then((stop) => stop());
  });
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && sheet && closeSheet()} />

<div class="cb-window">
  <header class="cb-titlebar" data-tauri-drag-region>
    <div class="cb-title-left" data-tauri-drag-region>
      <BrandMark size={20} />
      <span data-tauri-drag-region>Yelloud</span>
    </div>

    <div class="cb-win-controls">
      <button type="button" class="cb-win-btn" title="Minimize" aria-label="Minimize" onclick={() => win?.minimize()}>
        <svg viewBox="0 0 10 10"><path d="M0.5 5h9" /></svg>
      </button>
      <button
        type="button"
        class="cb-win-btn"
        title={maximized ? "Restore" : "Maximize"}
        aria-label={maximized ? "Restore" : "Maximize"}
        onclick={() => win?.toggleMaximize()}
      >
        <svg viewBox="0 0 10 10">
          {#if maximized}
            <rect x="0.5" y="2.5" width="7" height="7" rx="1.2" /><path d="M3 0.5h5.2a1.3 1.3 0 0 1 1.3 1.3V7" />
          {:else}
            <rect x="0.5" y="0.5" width="9" height="9" rx="1.2" />
          {/if}
        </svg>
      </button>
      <button
        type="button"
        class="cb-win-btn close"
        title="Close to tray"
        aria-label="Close to tray"
        onclick={() => win?.close()}
      >
        <svg viewBox="0 0 10 10"><path d="M0.7 0.7l8.6 8.6M9.3 0.7L0.7 9.3" /></svg>
      </button>
    </div>
  </header>

  <div class="cb-nav-wrap" inert={sheet !== null}>
    <nav class="cb-nav" aria-label="Pages">
      {#each PAGES as name (name)}
        <button
          type="button"
          class="cb-nav-btn"
          class:active={page === name}
          aria-current={page === name ? "page" : undefined}
          onclick={() => open(name)}
        >
          {name}
        </button>
      {/each}
    </nav>
  </div>

  <main class="cb-body" bind:this={body} inert={sheet !== null}>
    <div class="cb-body-inner">
      <Problem />
      <Update />
      {#if page === "Level"}
        <Level />
      {:else if page === "Apps"}
        <Apps />
      {:else if page === "Tone"}
        <Tone onOpenSheet={openSheet} />
      {:else}
        <Settings />
      {/if}
    </div>
  </main>

  {#if sheet}
    <div class="cb-sheet-backdrop">
      <button type="button" class="backdrop-dismiss" tabindex="-1" aria-label="Close" onclick={closeSheet}></button>
      <div class="sheet-wrap">
        {#if sheet === "headphones"}
          <Headphones back={closeSheet} />
        {:else}
          <Equalizer back={closeSheet} />
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .cb-window {
    width: 100%;
    height: 100%;
    background: var(--cb-bg);
    color: var(--cb-text);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    position: relative;
  }

  .cb-titlebar {
    height: 42px;
    padding: 0 14px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 13px;
    font-weight: 700;
    flex-shrink: 0;
    -webkit-app-region: drag;
  }

  .cb-title-left {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--cb-text);
    letter-spacing: -0.02em;
  }

  .cb-win-controls {
    display: flex;
    gap: 3px;
    -webkit-app-region: no-drag;
  }

  .cb-win-btn {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--cb-muted);
    transition: background 0.14s ease, color 0.14s ease;
  }
  .cb-win-btn svg {
    width: 10px;
    height: 10px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.1;
    stroke-linecap: round;
  }
  .cb-win-btn:hover {
    background: var(--cb-chip-hover);
    color: var(--cb-text);
  }
  .cb-win-btn.close:hover {
    background: var(--cb-danger-bg);
    color: var(--cb-danger-text);
  }

  .cb-nav-wrap {
    padding: 0 14px 8px;
    flex-shrink: 0;
    width: 100%;
    max-width: 720px;
    margin: 0 auto;
  }

  .cb-nav {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 3px;
    padding: 3px;
    border-radius: 12px;
    background: var(--cb-recessed);
  }

  .cb-nav-btn {
    height: 30px;
    border-radius: 9px;
    font-size: 12px;
    font-weight: 600;
    color: var(--cb-muted);
    text-align: center;
    transition: all 0.16s ease;
  }
  .cb-nav-btn:hover {
    color: var(--cb-text);
  }
  .cb-nav-btn.active {
    background: var(--cb-card);
    color: var(--cb-text);
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.12);
  }

  .cb-body {
    flex: 1;
    min-height: 0;
    /* The scroll bar takes up 10 pixels on the right. */
    padding: 4px 4px 14px 14px;
    overflow-y: auto;
    scrollbar-gutter: stable;
  }

  .cb-body-inner {
    /* Fills the window, but does not fall apart in a tall one. */
    min-height: min(100%, 680px);
    max-width: 692px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .backdrop-dismiss {
    position: absolute;
    inset: 0;
    cursor: default;
  }

  .sheet-wrap {
    position: relative;
    z-index: 1;
    width: 100%;
    max-width: 560px;
    max-height: 92%;
    display: flex;
    flex-direction: column;
  }

  .sheet-wrap > :global(.cb-sheet) {
    max-height: 100%;
  }
</style>
