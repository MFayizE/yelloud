<!-- Ceramic Bento toggle switch with Yelloud amber-yellow gradient when active -->
<script lang="ts">
  let {
    name,
    about = "",
    on,
    change,
    compact = false,
  }: {
    name: string;
    about?: string;
    on: boolean;
    change: (on: boolean) => unknown;
    compact?: boolean;
  } = $props();
</script>

<div class="switch-row" class:compact>
  <div class="meta">
    <div class="title">{name}</div>
    {#if about}<div class="about">{about}</div>{/if}
  </div>
  <button
    type="button"
    role="switch"
    aria-checked={on}
    aria-label={name}
    class="cb-switch"
    class:on
    onclick={() => change(!on)}
  >
    <span class="thumb"></span>
  </button>
</div>

<style>
  .switch-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
  }
  .meta {
    min-width: 0;
  }
  .title {
    font-size: 12.5px;
    font-weight: 700;
    color: var(--cb-text);
  }
  .about {
    font-size: 10.8px;
    color: var(--cb-muted);
    line-height: 1.35;
    margin-top: 1px;
  }
  .cb-switch {
    width: 40px;
    height: 22px;
    border-radius: 999px;
    background: var(--cb-switch-off);
    padding: 2px;
    display: flex;
    align-items: center;
    transition: background 0.16s ease;
    flex-shrink: 0;
  }
  .cb-switch .thumb {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: #ffffff;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.22);
    transition: transform 0.18s cubic-bezier(0.2, 0.8, 0.2, 1);
  }
  .cb-switch.on {
    background: var(--cb-switch-on);
  }
  .cb-switch.on .thumb {
    transform: translateX(18px);
    background: var(--cb-switch-thumb-on);
  }
</style>
