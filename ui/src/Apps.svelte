<script lang="ts">
  import { app, deviceName, heard, reset, setLevel, setMuted, syncApps } from "./lib/app.svelte.ts";
  import AppRow from "./lib/AppRow.svelte";
  import ArcWatermark from "./lib/ArcWatermark.svelte";
  import BrandMark from "./lib/BrandMark.svelte";
  import LiquidSlider from "./lib/LiquidSlider.svelte";

  const anyOwn = $derived(app.apps.some((a) => a.own));
  const title = $derived(anyOwn ? "Everything else" : "Everything");
  const level = $derived(heard());
</script>

<div class="cb-app-card is-master">
  <ArcWatermark size={90} />

  <div class="cb-app-head">
    <div class="cb-app-id">
      <div class="cb-app-icon master-tile">
        <BrandMark size={18} />
      </div>
      <div class="cb-app-info">
        <div class="cb-app-name">{title}</div>
        <div class="cb-app-meta">Yelloud Master · {deviceName()}</div>
      </div>
    </div>

    <div class="cb-app-right">
      {#if anyOwn}
        <button type="button" class="cb-action-link sync-btn" onclick={syncApps}>Sync all</button>
      {/if}
      <span
        class="cb-app-val master-val"
        style:color={level > 100 ? "var(--cb-boost-text)" : "var(--cb-text)"}
      >
        {level}
      </span>
    </div>
  </div>

  <LiquidSlider
    across
    wheel={false}
    height={30}
    label="Volume of {title.toLowerCase()}"
    level={app.level}
    muted={app.muted}
    bypass={app.paused}
    set={setLevel}
    {reset}
    toggleMute={() => setMuted(!app.muted)}
  />
</div>

<div class="apps-list">
  {#each app.apps as program (program.id)}
    <AppRow {program} />
  {/each}
</div>

<div class="apps-hint">
  {app.apps.length
    ? "Drag a program to give it a level of its own."
    : "Programs appear here once they play something."}
</div>

<style>
  .cb-app-card {
    background: var(--cb-card);
    border: 1px solid var(--cb-border);
    border-radius: 15px;
    padding: 11px 13px;
    box-shadow: var(--cb-card-shadow);
    display: flex;
    flex-direction: column;
    gap: 8px;
    position: relative;
    overflow: hidden;
  }
  .cb-app-card.is-master {
    background: linear-gradient(135deg, var(--cb-master-tint), transparent 70%), var(--cb-card);
    border-color: rgba(255, 212, 0, 0.32);
    flex-shrink: 0;
  }
  .cb-app-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    position: relative;
    z-index: 1;
  }
  .cb-app-id {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
  }
  .cb-app-info {
    min-width: 0;
  }
  .master-tile {
    width: 30px;
    height: 30px;
    border-radius: 9px;
    background: #0b1220;
    border: 1px solid rgba(255, 212, 0, 0.35);
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }
  .cb-app-name {
    font-size: 12.8px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cb-app-meta {
    font-size: 10.5px;
    color: var(--cb-muted);
    margin-top: 1px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cb-app-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }
  .sync-btn {
    padding: 3px 8px;
    font-size: 10.5px;
  }
  .master-val {
    font-size: 24px;
    font-weight: 800;
    letter-spacing: -0.03em;
    font-variant-numeric: tabular-nums;
  }

  .apps-list {
    display: grid;
    grid-template-columns: 1fr;
    gap: 10px;
  }

  .apps-hint {
    text-align: center;
    font-size: 11.5px;
    color: var(--cb-muted);
    padding: 4px 6px;
    margin-top: auto;
  }

  /* Far below the list it would look lost. */
  @media (min-height: 760px) {
    .apps-hint {
      margin-top: 0;
    }
  }
  @media (min-width: 560px) {
    .apps-list {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
