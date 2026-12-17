<!-- While it is held, sound plays without equalizer and tuning. -->
<script lang="ts">
  import { onDestroy } from "svelte";
  import { compare } from "./app.svelte.ts";

  let held = $state(false);
  function hold(on: boolean) {
    if (on === held) return;
    held = on;
    void compare(on);
  }
  onDestroy(() => hold(false));
</script>

<button
  type="button"
  class="cb-chip-btn compare-btn"
  class:is-bypass={held}
  aria-pressed={held}
  onpointerdown={(e) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    hold(true);
  }}
  onpointerup={() => hold(false)}
  onpointercancel={() => hold(false)}
  onblur={() => hold(false)}
  onkeydown={(e) => (e.key === " " || e.key === "Enter") && hold(true)}
  onkeyup={() => hold(false)}
>
  {held ? "Playing without curve & tuning" : "Hold to hear it without"}
</button>

<style>
  .compare-btn {
    width: 100%;
    height: 32px;
    touch-action: none;
  }
</style>
