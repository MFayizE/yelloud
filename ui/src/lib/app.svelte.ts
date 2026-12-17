import { backend, type Mode, type View } from "./backend.ts";
import { step, voice } from "./scale.ts";

/** What the windows show. Filled by `connect` before anything is drawn. */
export const app = $state({} as View);

/** The hand on the slider knows best. Echoes of earlier positions would make it stutter. */
let holding = false;
let next: number | null = null;

export async function connect() {
  await backend.onView((view) => {
    const { level, muted } = app;
    Object.assign(app, view, holding ? { level, muted } : {});
  });
  Object.assign(app, await backend.call("get_view"));
}

export function hold(on: boolean) {
  holding = on;
}

export function setLevel(level: number) {
  app.level = level;
  app.muted = false;
  // A fast mouse reports far more positions than anyone can hear.
  if (next === null) {
    requestAnimationFrame(() => {
      void backend.call("set_level", { level: next! });
      next = null;
    });
  }
  next = level;
}

/** Back to how it was recorded. */
export const reset = () => setLevel(100);
export const isReset = () => app.level === 100 && !app.muted;
export const nudge = (by: number) => setLevel(step(app.level, by));
export const setMuted = (muted: boolean) => backend.call("set_muted", { muted });
export const setMode = (mode: Mode) => backend.call("set_mode", { mode });
export const setNight = (night: boolean) => backend.call("set_night", { night });
export const setAutostart = (on: boolean) => backend.call("set_autostart", { on });
export const setShortcuts = (on: boolean) => backend.call("set_shortcuts", { on });
export const solve = () => backend.call("solve");
export const hintSeen = () => backend.call("hint_seen");
export const openWindow = () => backend.call("open_window");
export const fitPopup = (height: number) => backend.call("fit_popup", { height });

export const MODES: Record<Mode, { name: string; about: string }> = {
  clean: { name: "Everything", about: "Balanced, for music and video" },
  laptop: { name: "Small speakers", about: "More bass than they really have" },
  movie: { name: "Film", about: "Dialogue up, explosions tamed" },
  voice: { name: "Speech", about: "Calls, podcasts, lectures" },
  pure: { name: "Untouched", about: "Only louder, nothing shaped" },
};

export const reading = () => (app.muted || app.level === 0 ? "Muted" : String(app.level));
/** How the reading is drawn. Muted is as quiet as it gets. */
export const readingStyle = () => voice(app.muted ? 0 : app.level);
export const spoken = () => (app.muted ? `Muted, set to ${app.level} percent` : `${app.level} percent`);

/** "BenQ GW2490T (NVIDIA High Definition Audio)" to its two parts. */
export function deviceName() {
  const device = app.device.replace(/\((R|TM)\)/g, "");
  const [, name, driver] = /^(.*?)\s*\((.*)\)$/.exec(device) ?? [];
  if (!name) return device || "No output";
  // "Speakers (Realtek Audio)" says little without its second half, "Headphones (JBL)" nothing.
  return /^(speakers?|headphones?|headset|digital output|line out)$/i.test(name) ? `${driver}, ${name.toLowerCase()}` : name;
}
