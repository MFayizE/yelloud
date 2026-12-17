import "./app.css";
import { mount } from "svelte";
import Popup from "./Popup.svelte";
import { connect } from "./lib/app.svelte.ts";
import { backend } from "./lib/backend.ts";
import { followTheme } from "./lib/theme.svelte.ts";

await connect();
followTheme();
mount(Popup, { target: document.body });
await Promise.all(
  ["Manrope Variable", "JetBrains Mono Variable"].map((f) => document.fonts.load(`16px '${f}'`)),
);
void backend.call("drawn");
