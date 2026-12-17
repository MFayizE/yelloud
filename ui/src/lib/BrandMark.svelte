<!-- Official Yelloud 2-wave symbol from Yelloud Brand Kit (01-Master-Logos/Symbol-Only/yelloud-symbol.svg) -->
<script lang="ts">
  let {
    size = 20,
    variant = "brand",
  }: {
    size?: number;
    variant?: "brand" | "dark" | "light";
  } = $props();

  const uid = $props.id();
  const h = $derived(Math.round((size * 108) / 116 * 10) / 10);
  const solid = $derived(variant === "dark" ? "#0B1220" : variant === "light" ? "#F3F6FA" : null);
</script>

<svg
  width={size}
  height={h}
  viewBox="0 0 116 108"
  fill="none"
  aria-hidden="true"
  style="flex-shrink:0;display:block;"
>
  {#if !solid}
    <defs>
      <linearGradient id="{uid}-tri" x1="12%" y1="6%" x2="36%" y2="96%">
        <stop offset="0%" stop-color="#FFE828" />
        <stop offset="38%" stop-color="#FFD400" />
        <stop offset="76%" stop-color="#FF9E00" />
        <stop offset="100%" stop-color="#FF7A00" />
      </linearGradient>
      <linearGradient id="{uid}-spec" x1="65%" y1="10%" x2="25%" y2="75%">
        <stop offset="0%" stop-color="#FFF469" stop-opacity="0.55" />
        <stop offset="55%" stop-color="#FFF469" stop-opacity="0.12" />
        <stop offset="100%" stop-color="#FFF469" stop-opacity="0" />
      </linearGradient>
      <linearGradient id="{uid}-rim" x1="0%" y1="100%" x2="50%" y2="45%">
        <stop offset="0%" stop-color="#FF6A00" stop-opacity="0.35" />
        <stop offset="100%" stop-color="#FF6A00" stop-opacity="0" />
      </linearGradient>
      <linearGradient id="{uid}-arc" x1="0%" y1="0%" x2="0%" y2="100%">
        <stop offset="0%" stop-color="#FFE624" />
        <stop offset="50%" stop-color="#FFD400" />
        <stop offset="100%" stop-color="#FF8A00" />
      </linearGradient>
      <clipPath id="{uid}-clip">
        <path d="M 14 28 C 14 14 25 8 36 15 L 70 43 C 79 49 79 59 70 65 L 36 93 C 25 100 14 94 14 80 Z" />
      </clipPath>
    </defs>
  {/if}

  <g transform="rotate(13 52 54)">
    <path
      d="M 14 28 C 14 14 25 8 36 15 L 70 43 C 79 49 79 59 70 65 L 36 93 C 25 100 14 94 14 80 Z"
      fill={solid ?? `url(#${uid}-tri)`}
    />
    {#if !solid}
      <g clip-path="url(#{uid}-clip)">
        <rect x="0" y="0" width="120" height="112" fill="url(#{uid}-spec)" />
        <rect x="0" y="0" width="120" height="112" fill="url(#{uid}-rim)" />
      </g>
    {/if}
    <path
      d="M 78.3 28.8 A 45 45 0 0 1 78.3 79.2"
      fill="none"
      stroke={solid ?? `url(#${uid}-arc)`}
      stroke-width="9"
      stroke-linecap="round"
    />
    <path
      d="M 89.8 15.8 A 62 62 0 0 1 89.8 92.2"
      fill="none"
      stroke={solid ?? `url(#${uid}-arc)`}
      stroke-width="9"
      stroke-linecap="round"
    />
  </g>
</svg>
