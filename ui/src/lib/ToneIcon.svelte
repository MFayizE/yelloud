<script lang="ts">
  import type { Mode } from "./backend.ts";

  let { mode }: { mode: Mode } = $props();
</script>

<svg width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true">
  {#if mode === "clean"}
    <path
      d="M3 12h2.5l2-5 3 10 2.5-7 2 3.5 2-1.5H21"
      stroke="currentColor"
      stroke-width="1.8"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  {:else if mode === "laptop"}
    <path
      d="M3 14c2.5-6 5-6 7-1s4 4 6 0 3.5-2 5 1"
      stroke="currentColor"
      stroke-width="1.8"
      stroke-linecap="round"
    />
  {:else if mode === "movie"}
    <rect x="4" y="6" width="16" height="12" rx="2.5" stroke="currentColor" stroke-width="1.7" />
    <path d="M9.5 9.8l5 2.2-5 2.2V9.8z" fill="currentColor" />
  {:else if mode === "voice"}
    <path
      d="M12 4a3 3 0 013 3v4a3 3 0 11-6 0V7a3 3 0 013-3z"
      stroke="currentColor"
      stroke-width="1.7"
    />
    <path d="M7 11a5 5 0 0010 0M12 16v4" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
  {:else}
    <path d="M4 12h16" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" />
    <circle cx="12" cy="12" r="2.5" fill="currentColor" />
  {/if}
</svg>
