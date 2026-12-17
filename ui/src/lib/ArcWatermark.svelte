<script lang="ts">
  let { size = 110 }: { size?: number } = $props();
  const uid = $props.id();
  const cx = $derived(size * 0.78);
  const cy = $derived(size * 0.22);
</script>

<svg
  class="cb-arc-pattern"
  width={size}
  height={size}
  viewBox="0 0 {size} {size}"
  fill="none"
  aria-hidden="true"
>
  <defs>
    <linearGradient id="{uid}-g" x1="10%" y1="5%" x2="90%" y2="95%">
      <stop offset="0%" stop-color="#FFD400" />
      <stop offset="100%" stop-color="#FF8A00" />
    </linearGradient>
  </defs>
  <circle {cx} {cy} r={size * 0.29} stroke="url(#{uid}-g)" stroke-width="1.4" />
  <circle {cx} {cy} r={size * 0.47} stroke="url(#{uid}-g)" stroke-width="1.2" />
  <circle {cx} {cy} r={size * 0.65} stroke="url(#{uid}-g)" stroke-width="1" />
</svg>
