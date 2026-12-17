import "./app.css";
import { mount } from "svelte";
import Popup from "./Popup.svelte";
import { connect } from "./lib/app.svelte.ts";
import { backend } from "./lib/backend.ts";

await connect();
mount(Popup, { target: document.body });
await document.fonts.load("16px Archivo");
void backend.call("drawn");
