import { app } from "./app.svelte.ts";

const darkWindows = matchMedia("(prefers-color-scheme: dark)");

function apply() {
  const dark = app.theme === "system" ? darkWindows.matches : app.theme === "dark";
  const page = document.documentElement;
  page.classList.toggle("cb-theme-dark", dark);
  page.style.colorScheme = dark ? "dark" : "light";
}

/** Light or dark as chosen in the settings, or as in Windows. Call it once the settings are known. */
export function followTheme() {
  apply();
  darkWindows.addEventListener("change", apply);
  $effect.root(() => {
    $effect(apply);
  });
}
