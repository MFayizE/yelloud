<!-- What is wrong, and the button that solves it. A pause is not a problem: it was asked for. -->
<script lang="ts">
  import { app, solve } from "./app.svelte.ts";
</script>

{#if !app.status.ok && !app.paused}
  <div class="cb-card problem" role="alert">
    <span>{app.status.text}</span>
    {#if app.status.fix}
      <button type="button" class="cb-chip-btn is-boost" onclick={solve}>{app.status.fix}</button>
    {/if}
  </div>
{/if}

<style>
  .problem {
    padding: 9px 12px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    border-color: rgba(239, 68, 68, 0.32);
    background: var(--cb-danger-bg);
    color: var(--cb-danger-text);
    font-size: 11.5px;
    font-weight: 600;
    line-height: 1.35;
  }
  button {
    height: 26px;
    font-size: 11px;
    flex-shrink: 0;
  }
</style>
