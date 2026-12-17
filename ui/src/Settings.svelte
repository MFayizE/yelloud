<script lang="ts">
  import { app, setAutostart, setProtect, setShortcuts } from "./lib/app.svelte.ts";
  import Switch from "./lib/Switch.svelte";

  const percent = $derived(Math.round(app.hearing.week * 100));
  const hours = $derived(app.hearing.hours);
</script>

<main>
  <Switch
    name="Start with Windows"
    about="Without the app, sound plays as usual"
    on={app.autostart}
    change={setAutostart}
  />
  <h2>Your ears this week</h2>
  <div class="week" role="img" aria-label="{percent} percent of what is safe in a week, estimated">
    <span style:width="{Math.min(100, percent)}%"></span>
    <b>{percent}%</b>
  </div>
  <p>
    Of what is safe, in {hours} {hours === 1 ? "hour" : "hours"} on headphones. An estimate: a PC can't
    measure how loud yours really are.
  </p>
  <Switch
    name="Protect my ears"
    about="At 100%, slowly turn headphones down to a safe level"
    on={app.hearing.protect}
    change={setProtect}
  />
  <Switch name="Keyboard shortcuts" about="Work in every program" on={app.shortcuts} change={setShortcuts} />
  <dl class:off={!app.shortcuts}>
    <dt>Ctrl + Alt + ↑</dt>
    <dd>louder</dd>
    <dt>Ctrl + Alt + ↓</dt>
    <dd>quieter</dd>
    <dt>Ctrl + Alt + B</dt>
    <dd>pause, to compare</dd>
  </dl>
  <h2>On the icon by the clock</h2>
  <dl>
    <dt>Scroll</dt>
    <dd>louder, quieter</dd>
    <dt>Click</dt>
    <dd>small volume control</dd>
    <dt>Middle click</dt>
    <dd>mute</dd>
  </dl>
  <footer>Open Sound Booster {app.version}</footer>
</main>

<style>
  main {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
  }
  h2 {
    margin: 18px 14px 6px;
    font-size: 14px;
    font-weight: 650;
  }
  dl {
    margin: 2px 14px 0;
    display: grid;
    grid-template-columns: 112px 1fr;
    gap: 3px 10px;
    font-size: 13px;
  }
  .off {
    text-decoration: line-through;
  }
  dt {
    font-weight: 550;
  }
  dd {
    margin: 0;
  }
  .week {
    flex: none;
    position: relative;
    margin: 0 14px;
    height: 34px;
    outline: 1px solid var(--ink);
  }
  .week span {
    position: absolute;
    inset: 0 auto 0 0;
    background: var(--normal);
    border-right: 2px solid var(--ink);
  }
  .week b {
    position: relative;
    display: block;
    padding: 0 9px;
    font-size: 22px;
    line-height: 34px;
    font-variation-settings: "wdth" 84, "wght" 500;
  }
  p {
    margin: 6px 14px 4px;
    font-size: 13px;
  }
  footer {
    margin: auto 14px 12px;
    padding-top: 16px;
    font-size: 12px;
  }
</style>
