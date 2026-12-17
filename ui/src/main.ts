import "./app.css";
import { mount } from "svelte";
import Window from "./Window.svelte";
import { connect } from "./lib/app.svelte.ts";
import { backend } from "./lib/backend.ts";

await connect();
mount(Window, { target: document.body });
// The window stays invisible until now, so nobody sees it empty.
await document.fonts.load("16px Archivo");
void backend.call("drawn");
