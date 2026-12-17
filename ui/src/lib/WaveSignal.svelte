<script lang="ts">
  let { animating = false }: { animating?: boolean } = $props();
</script>

<span class="yelloud-wave" class:animating aria-hidden="true">
  <span></span>
  <span></span>
  <span></span>
  <span></span>
</span>

<style>
  .yelloud-wave {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    height: 12px;
  }
  /* Scaled rather than resized, which costs next to nothing while it moves. */
  .yelloud-wave span {
    width: 2px;
    height: 12px;
    border-radius: 999px;
    background: currentColor;
    transform: scaleY(0.17);
    opacity: 0.45;
  }
  .animating span {
    opacity: 1;
    transform: scaleY(0.6);
    animation: wave 0.9s ease-in-out infinite;
    --from: 0.25;
    --to: 0.75;
  }
  .animating span:nth-child(2) {
    animation-duration: 0.7s;
    --from: 0.92;
    --to: 0.33;
  }
  .animating span:nth-child(3) {
    animation-duration: 0.6s;
    --from: 0.5;
    --to: 1;
  }
  .animating span:nth-child(4) {
    animation-duration: 0.8s;
    --from: 0.92;
    --to: 0.33;
  }
  @keyframes wave {
    0%,
    100% {
      transform: scaleY(var(--from));
    }
    50% {
      transform: scaleY(var(--to));
    }
  }
</style>
