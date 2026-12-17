// The part of the app that runs outside the window: everything here is answered in Rust.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Band } from "./curve.ts";

export interface Status {
  /** Nothing is wrong. */
  ok: boolean;
  text: string;
  /** What the button that solves the problem says. */
  fix: string | null;
}

export type Theme = "system" | "light" | "dark";

export type Mode = "clean" | "laptop" | "movie" | "voice" | "pure";

export interface App {
  id: string;
  name: string;
  level: number;
  /** Has a level of its own instead of following everything else. */
  own: boolean;
  playing: boolean;
}

export interface Headphone {
  id: number;
  name: string;
  by: string;
  form: string;
}

export interface Equalizer {
  on: boolean;
  bands: Band[];
}

/** Everything the windows show. Settings belong to the device in use. */
export interface View {
  device: string;
  level: number;
  muted: boolean;
  mode: Mode;
  night: boolean;
  paused: boolean;
  status: Status;
  autostart: boolean;
  shortcuts: boolean;
  /** Explain where the app went when its window is closed. */
  show_hint: boolean;
  apps: App[];
  tuning: { name: string; by: string } | null;
  /** What the headphone in use probably is. */
  guess: Headphone | null;
  equalizer: Equalizer;
  curves: { name: string; bands: Band[] }[];
  hearing: {
    headphones: boolean;
    /** Share of what is safe in a week. */
    week: number;
    hours: number;
    protect: boolean;
    eased_db: number;
  };
  theme: Theme;
  /** Look for new versions once a day. */
  find_updates: boolean;
  update: {
    /** The new version, if there is one. */
    version: string | null;
    step: "ready" | "loading" | "starting" | "lost" | "refused";
    percent: number;
    /** Not now. */
    later: boolean;
    look: "never" | "busy" | "done" | "failed";
    /** This version runs for the first time, after an update. */
    is_new: boolean;
  };
  version: string;
}

interface Commands {
  get_view: [void, View];
  drawn: [void, void];
  set_level: [{ level: number }, void];
  set_muted: [{ muted: boolean }, void];
  set_paused: [{ paused: boolean }, void];
  set_mode: [{ mode: Mode }, void];
  set_night: [{ night: boolean }, void];
  set_app_level: [{ id: string; level: number | null }, void];
  find_headphones: [{ query: string }, Headphone[]];
  set_tuning: [{ id: number | null }, void];
  set_equalizer: [{ equalizer: Equalizer }, void];
  keep_curve: [{ name: string }, void];
  drop_curve: [{ name: string }, void];
  compare: [{ flat: boolean }, void];
  set_protect: [{ on: boolean }, void];
  set_autostart: [{ on: boolean }, void];
  set_shortcuts: [{ on: boolean }, void];
  set_theme: [{ theme: Theme }, void];
  set_find_updates: [{ on: boolean }, void];
  find_update: [void, void];
  install_update: [void, void];
  update_later: [void, void];
  show_news: [void, void];
  solve: [void, void];
  hint_seen: [void, void];
  open_window: [void, void];
  fit_popup: [{ height: number }, void];
}

export interface Backend {
  call<C extends keyof Commands>(name: C, args?: Commands[C][0]): Promise<Commands[C][1]>;
  onView(react: (view: View) => void): Promise<unknown>;
}

const tauri: Backend = {
  call: (name, args) => invoke(name, args ?? {}),
  onView: (react) => listen<View>("view", (e) => react(e.payload)),
};

/** Lets the windows be looked at in a browser: /?level=200&device=Headphones&... */
async function pretend(): Promise<Backend> {
  const { pretendBackend } = await import("./pretend.ts");
  return pretendBackend();
}

export const backend: Backend =
  import.meta.env.DEV && !("__TAURI_INTERNALS__" in window) ? await pretend() : tauri;
