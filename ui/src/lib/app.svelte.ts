import { backend, type Equalizer, type Mode, type View } from "./backend.ts";
import { voice } from "./scale.ts";

/** What the windows show. Filled by `connect` before anything is drawn. */
export const app = $state({} as View);

/** Which level is being dragged right now: "" for everything, or the id of a program. */
let held: string | null = null;

export async function connect() {
  await backend.onView((view) => {
    // The hand on the slider knows best. Echoes of earlier positions would make it stutter.
    if (held === "") {
      view = { ...view, level: app.level, muted: app.muted };
    } else if (held !== null) {
      const mine = app.apps.find((a) => a.id === held);
      view = { ...view, apps: view.apps.map((a) => (mine && a.id === held ? mine : a)) };
    }
    Object.assign(app, view);
  });
  Object.assign(app, await backend.call("get_view"));
}

export function hold(what: string | null) {
  held = what;
}

/** Sends only the latest of many changes. A fast mouse reports more than anyone can hear. */
function latest<T>(send: (value: T) => unknown) {
  let next: { value: T } | null = null;
  return (value: T) => {
    if (!next) {
      requestAnimationFrame(() => {
        send(next!.value);
        next = null;
      });
    }
    next = { value };
  };
}

const sendLevel = latest((level: number) => backend.call("set_level", { level }));
const sendAppLevel = latest((a: { id: string; level: number | null }) => backend.call("set_app_level", a));
const sendEqualizer = latest((equalizer: Equalizer) => backend.call("set_equalizer", { equalizer }));

export function setLevel(level: number) {
  app.level = level;
  app.muted = false;
  sendLevel(level);
}

/** `null` lets the program follow everything else again. */
export function setAppLevel(id: string, level: number | null) {
  const a = app.apps.find((a) => a.id === id);
  if (a) Object.assign(a, { own: level !== null, level: level ?? app.level });
  sendAppLevel({ id, level });
}

export function setEqualizer(equalizer: Equalizer) {
  app.equalizer = equalizer;
  sendEqualizer(equalizer);
}

/** Back to how it was recorded. */
export const reset = () => setLevel(100);
export const isReset = () => app.level === 100 && !app.muted;
export const setMuted = (muted: boolean) => backend.call("set_muted", { muted });
export const setMode = (mode: Mode) => backend.call("set_mode", { mode });
export const setNight = (night: boolean) => backend.call("set_night", { night });
export const findHeadphones = (query: string) => backend.call("find_headphones", { query });
export const setTuning = (id: number | null) => backend.call("set_tuning", { id });
export const keepCurve = (name: string) => backend.call("keep_curve", { name });
export const dropCurve = (name: string) => backend.call("drop_curve", { name });
export const compare = (flat: boolean) => backend.call("compare", { flat });
export const setProtect = (on: boolean) => backend.call("set_protect", { on });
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

export const reading = (level = app.level, muted = app.muted) =>
  muted || level === 0 ? "Muted" : String(level);
/** How the reading is drawn. Muted is as quiet as it gets. */
export const readingStyle = () => voice(app.muted ? 0 : app.level);

/** "BenQ GW2490T (NVIDIA High Definition Audio)" to what people call it. */
export function deviceName() {
  const device = app.device.replace(/\((R|TM)\)/g, "");
  const [, name, driver] = /^(.*?)\s*\((.*)\)$/.exec(device) ?? [];
  if (!name) return device || "No output";
  // "Headphones (JBL Live 770NC)" says it in the second half.
  if (/^(headphones?|headset)$/i.test(name)) return driver;
  // "Speakers (Realtek Audio)" needs both.
  return /^(speakers?|digital output|line out)$/i.test(name) ? `${driver}, ${name.toLowerCase()}` : name;
}
