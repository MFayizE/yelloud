<!-- Tells about a new version, installs it, and says when it is done. -->
<script lang="ts">
  import { app, installUpdate, showNews, updateLater } from "./app.svelte.ts";

  const update = $derived(app.update);
  const working = $derived(update.step === "loading" || update.step === "starting");

  const text = $derived.by(() => {
    if (update.is_new) return { title: `Yelloud is now ${app.version}`, about: "" };
    if (!update.version || update.later) return null;
    switch (update.step) {
      case "loading":
        return {
          title: `Getting Yelloud ${update.version}`,
          about: "Then sound stops for a few seconds.",
        };
      case "starting":
        return { title: "Almost done", about: "Windows asks for your permission." };
      case "lost":
        return { title: "The update did not arrive", about: "Check your connection." };
      case "refused":
        return { title: "Not updated", about: "Windows needs your permission for it." };
      default:
        return { title: `Yelloud ${update.version} is here`, about: "" };
    }
  });
</script>

{#if text}
  <div class="cb-card update" role="status">
    <div class="line">
      <div class="text">
        <div class="title">{text.title}</div>
        {#if text.about}
          <div class="about">{text.about}</div>
        {:else}
          <button type="button" class="about news" onclick={showNews}>What's new</button>
        {/if}
      </div>
      {#if update.step === "loading" && !update.is_new}
        <span class="percent">{update.percent}%</span>
      {:else if !working || update.is_new}
        <div class="buttons">
          {#if !update.is_new}
            <button type="button" class="cb-chip-btn is-boost" onclick={installUpdate}>
              {update.step === "ready" ? "Update" : "Try again"}
            </button>
          {/if}
          <button type="button" class="later" title="Not now" aria-label="Not now" onclick={updateLater}>
            <svg viewBox="0 0 10 10"><path d="M1 1l8 8M9 1L1 9" /></svg>
          </button>
        </div>
      {/if}
    </div>
    {#if update.step === "loading" && !update.is_new}
      <div
        class="bar"
        role="progressbar"
        aria-label="Download"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={update.percent}
      >
        <div style:width="{update.percent}%"></div>
      </div>
    {/if}
  </div>
{/if}

<style>
  .update {
    padding: 9px 12px;
    background: linear-gradient(135deg, var(--cb-master-tint), transparent 70%), var(--cb-card);
    border-color: rgba(255, 212, 0, 0.32);
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 26px;
  }
  .text {
    min-width: 0;
  }
  .title {
    font-size: 12px;
    font-weight: 700;
    line-height: 1.3;
  }
  .about {
    font-size: 10.5px;
    color: var(--cb-muted);
    line-height: 1.35;
  }
  .news {
    color: var(--cb-link-text);
    font-weight: 600;
  }
  .news:hover {
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .buttons {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-shrink: 0;
  }
  .buttons .cb-chip-btn {
    height: 26px;
    padding: 0 9px;
    font-size: 11px;
  }
  .later {
    width: 22px;
    height: 26px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--cb-muted);
  }
  .later:hover {
    color: var(--cb-text);
    background: var(--cb-chip-bg);
  }
  .later svg {
    width: 8px;
    height: 8px;
    stroke: currentColor;
    stroke-width: 1.3;
    stroke-linecap: round;
  }
  .percent {
    font-family: var(--font-mono);
    font-size: 12px;
    font-weight: 700;
    color: var(--cb-boost-small);
  }
  .bar {
    height: 6px;
    margin-top: 7px;
    border-radius: 999px;
    background: var(--cb-track);
    overflow: hidden;
  }
  .bar div {
    height: 100%;
    border-radius: 999px;
    background: linear-gradient(90deg, var(--brand-orange), var(--brand-yellow));
    transition: width 0.15s linear;
  }
</style>
