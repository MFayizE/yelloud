<script lang="ts">
  import { app, setAutostart, setShortcuts } from "./lib/app.svelte.ts";
  import Switch from "./lib/Switch.svelte";
</script>

<main>
  <Switch
    name="Start with Windows"
    about="Without the app, sound plays as usual"
    on={app.autostart}
    change={setAutostart}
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
  footer {
    margin: auto 14px 12px;
    padding-top: 16px;
    font-size: 12px;
  }
</style>
