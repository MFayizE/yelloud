import "./app.css";
import { mount } from "svelte";
import Window from "./Window.svelte";
import { connect } from "./lib/app.svelte.ts";
import { backend } from "./lib/backend.ts";
import { followTheme } from "./lib/theme.svelte.ts";

await connect();
followTheme();
mount(Window, { target: document.body });
// The window stays invisible until now, so nobody sees it empty.
await Promise.all(
  ["Manrope Variable", "JetBrains Mono Variable"].map((f) => document.fonts.load(`16px '${f}'`)),
);
void backend.call("drawn");
