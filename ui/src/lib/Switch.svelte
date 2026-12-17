<!-- On is said loudly, off quietly. -->
<script lang="ts">
  let {
    name,
    about = "",
    on,
    change,
  }: { name: string; about?: string; on: boolean; change: (on: boolean) => unknown } = $props();
</script>

<button role="switch" aria-checked={on} onclick={() => change(!on)}>
  <span>
    <b>{name}</b>
    {#if about}<small>{about}</small>{/if}
  </span>
  <span class="state" aria-hidden="true">{on ? "On" : "Off"}</span>
</button>

<style>
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    padding: 9px 14px;
  }
  button:hover {
    background: var(--normal);
  }
  b {
    display: block;
    font-weight: 550;
  }
  small {
    font-size: 13px;
  }
  .state {
    font-size: 21px;
    font-variation-settings: "wdth" 70, "wght" 300;
  }
  [aria-checked="true"] .state {
    font-variation-settings: "wdth" 118, "wght" 850;
  }
</style>
