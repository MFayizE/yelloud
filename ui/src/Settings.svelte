<script lang="ts">
  import {
    app,
    findUpdate,
    installUpdate,
    setAutostart,
    setFindUpdates,
    setProtect,
    setShortcuts,
    setTheme,
  } from "./lib/app.svelte.ts";
  import type { Theme } from "./lib/backend.ts";
  import BrandMark from "./lib/BrandMark.svelte";
  import { arrows } from "./lib/radio.ts";
  import Switch from "./lib/Switch.svelte";

  const percent = $derived(Math.round((app.hearing?.week ?? 0) * 100));
  const hours = $derived(app.hearing?.hours ?? 0);
  const doseBg = $derived(
    percent >= 90 ? "#EF4444" : "linear-gradient(90deg, #FFD400, #FF8A00)",
  );

  const working = $derived(app.update.step === "loading" || app.update.step === "starting");
  const news = $derived.by(() => {
    if (working) return "Updating…";
    if (app.update.version) return `Yelloud ${app.update.version} is here`;
    if (app.update.look === "busy") return "Looking…";
    if (app.update.look === "failed") return "Could not look. Try again later.";
    return app.update.look === "done" ? "You have the latest version" : `Version ${app.version}`;
  });

  const THEMES: { id: Theme; label: string; about: string }[] = [
    { id: "system", label: "System", about: "Light or dark, like Windows" },
    { id: "light", label: "Light", about: "Always light" },
    { id: "dark", label: "Dark", about: "Always dark" },
  ];
</script>

<div class="cb-card">
  <Switch
    name="Start with Windows"
    about="Without the app, sound plays as usual"
    on={app.autostart}
    change={setAutostart}
  />
</div>

<div class="cb-card ear-card">
  <div>
    <div class="ear-head">
      <span class="card-title">Your ears this week</span>
      <span
        class="ear-pct"
        style:color={percent > 0 ? "var(--cb-boost-small)" : "var(--cb-text)"}
      >
        {percent}%
      </span>
    </div>
    <div class="cb-dose-bar" role="img" aria-label="{percent} percent of what is safe in a week, estimated">
      <div class="cb-dose-fill" style:width="{Math.min(100, percent)}%" style:background={doseBg}></div>
    </div>
    <div class="ear-desc">
      Of what is safe, in {hours} {hours === 1 ? "hour" : "hours"} on headphones. An estimate: a PC can't
      measure how loud yours really are.
    </div>
  </div>

  <div class="ear-divider">
    <Switch
      name="Protect my ears"
      about="At 100%, slowly turn headphones down to a safe level"
      on={app.hearing?.protect ?? false}
      change={setProtect}
    />
  </div>
</div>

<div class="cb-card shortcuts-card">
  <div class="shortcuts-top">
    <Switch
      name="Keyboard shortcuts"
      about="Work in every program"
      on={app.shortcuts}
      change={setShortcuts}
    />
  </div>
  <div class="shortcuts-list" class:dimmed={!app.shortcuts}>
    <div class="shortcut-row">
      <span class="keys"><kbd class="kbd">Ctrl</kbd><kbd class="kbd">Alt</kbd><kbd class="kbd">↑</kbd></span>
      <span class="key-desc">louder</span>
    </div>
    <div class="shortcut-row">
      <span class="keys"><kbd class="kbd">Ctrl</kbd><kbd class="kbd">Alt</kbd><kbd class="kbd">↓</kbd></span>
      <span class="key-desc">quieter</span>
    </div>
    <div class="shortcut-row">
      <span class="keys"><kbd class="kbd">Ctrl</kbd><kbd class="kbd">Alt</kbd><kbd class="kbd">B</kbd></span>
      <span class="key-desc">pause, to compare</span>
    </div>
  </div>
</div>

<div class="cb-card tray-card">
  <div class="tray-title">On the icon by the clock</div>
  <div class="tray-row"><span>Scroll</span><span class="tray-val">louder, quieter</span></div>
  <div class="tray-row"><span>Click</span><span class="tray-val">small volume control</span></div>
  <div class="tray-row"><span>Middle click</span><span class="tray-val">mute</span></div>
</div>

<div class="cb-card theme-card">
  <div class="theme-meta">
    <div class="card-title">Appearance</div>
    <div class="theme-sub">{THEMES.find((t) => t.id === app.theme)?.about}</div>
  </div>
  <div class="theme-pills" role="radiogroup" aria-label="Appearance">
    {#each THEMES as { id, label }, i (id)}
      <button
        type="button"
        role="radio"
        aria-checked={app.theme === id}
        tabindex={app.theme === id ? 0 : -1}
        class="theme-pill"
        class:active={app.theme === id}
        onclick={() => setTheme(id)}
        onkeydown={(e) => arrows(e, i, (to) => setTheme(THEMES[to].id))}
      >
        {label}
      </button>
    {/each}
  </div>
</div>

<div class="cb-card updates-card">
  <Switch
    name="Look for updates"
    about="Every day, at GitHub"
    on={app.find_updates}
    change={setFindUpdates}
  />
  <div class="news" aria-live="polite">
    <span>{news}</span>
    {#if app.update.version}
      <button type="button" class="cb-chip-btn is-boost" disabled={working} onclick={installUpdate}>Update</button>
    {:else}
      <button type="button" class="cb-chip-btn" disabled={app.update.look === "busy"} onclick={findUpdate}>
        Look now
      </button>
    {/if}
  </div>
</div>

<div class="cb-brand-footer-card">
  <div class="brand-left">
    <BrandMark size={22} />
    <div>
      <div class="brand-name">Yelloud<sup class="tm">™</sup></div>
      <div class="brand-tagline">Take Control of Your App Volumes</div>
    </div>
  </div>
  <span class="brand-ver">v{app.version}</span>
</div>

<style>
  .card-title {
    font-size: 12.5px;
    font-weight: 700;
  }

  .ear-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .ear-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
  }
  .ear-pct {
    font-family: var(--font-mono);
    font-size: 15px;
    font-weight: 800;
  }
  .cb-dose-bar {
    height: 10px;
    border-radius: 999px;
    background: var(--cb-track);
    overflow: hidden;
    margin: 8px 0 6px;
  }
  .cb-dose-fill {
    height: 100%;
    border-radius: 999px;
    transition: width 0.25s ease;
  }
  .ear-desc {
    font-size: 10.5px;
    line-height: 1.4;
    color: var(--cb-muted);
  }
  .ear-divider {
    border-top: 1px solid var(--cb-border);
    padding-top: 10px;
  }

  .shortcuts-card {
    padding: 0;
  }
  .shortcuts-top {
    padding: 11px 14px;
    border-bottom: 1px solid var(--cb-border);
  }
  .shortcuts-list {
    padding: 10px 14px;
    background: var(--cb-card-2);
    display: flex;
    flex-direction: column;
    gap: 6px;
    transition: opacity 0.16s ease;
  }
  .shortcuts-list.dimmed {
    opacity: 0.45;
  }
  .shortcut-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 11.5px;
  }
  .keys {
    display: flex;
    gap: 4px;
  }
  .key-desc {
    color: var(--cb-muted);
  }

  .tray-card {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .tray-title {
    font-size: 11.5px;
    font-weight: 700;
    color: var(--cb-muted);
  }
  .tray-row {
    display: flex;
    justify-content: space-between;
    font-size: 12px;
  }
  .tray-val {
    color: var(--cb-muted);
  }

  .theme-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }
  .theme-sub {
    font-size: 10.5px;
    color: var(--cb-muted);
    margin-top: 1px;
  }
  .theme-pills {
    display: flex;
    gap: 3px;
    padding: 3px;
    border-radius: 10px;
    background: var(--cb-recessed);
  }
  .theme-pill {
    padding: 4px 9px;
    border-radius: 7px;
    font-size: 11px;
    font-weight: 600;
    color: var(--cb-muted);
    transition: all 0.15s ease;
  }
  .theme-pill:hover {
    color: var(--cb-text);
  }
  .theme-pill.active {
    background: var(--cb-card);
    color: var(--cb-text);
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.12);
  }

  .news {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--cb-border);
    font-size: 11.5px;
    color: var(--cb-muted);
  }
  .news button {
    height: 26px;
    font-size: 11px;
    flex-shrink: 0;
  }

  .cb-brand-footer-card {
    background: linear-gradient(135deg, #0b1220, #162033);
    border: 1px solid rgba(255, 212, 0, 0.28);
    border-radius: 14px;
    padding: 12px 14px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    color: #f3f6fa;
    flex-shrink: 0;
  }
  .brand-left {
    display: flex;
    align-items: center;
    gap: 9px;
  }
  .brand-name {
    font-size: 13px;
    font-weight: 800;
    letter-spacing: -0.02em;
  }
  .tm {
    font-size: 8px;
    opacity: 0.75;
    font-weight: 600;
  }
  .brand-tagline {
    font-size: 9.8px;
    color: #93a3b8;
  }
  .brand-ver {
    font-family: var(--font-mono);
    font-size: 10.5px;
    font-weight: 700;
    color: #ffd400;
    flex-shrink: 0;
  }
</style>
