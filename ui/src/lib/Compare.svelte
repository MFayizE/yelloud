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
  aria-pressed={held}
  onpointerdown={(e) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    hold(true);
  }}
  onpointerup={() => hold(false)}
  onpointercancel={() => hold(false)}
  onblur={() => hold(false)}
  onkeydown={(e) => (e.key === " " || e.key === "Enter") && hold(true)}
  onkeyup={() => hold(false)}>{held ? "Without it" : "Hold to hear it without"}</button
>

<style>
  button {
    display: block;
    width: 100%;
    padding: 11px 14px;
    border-top: 1px solid var(--ink);
    font-weight: 550;
    touch-action: none;
  }
  button:hover {
    background: var(--normal);
  }
  [aria-pressed="true"] {
    background: var(--ink);
    color: var(--ground);
  }
</style>
