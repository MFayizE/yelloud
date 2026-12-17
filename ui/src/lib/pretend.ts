import type { Backend, Headphone, Mode, Theme, View } from "./backend.ts";
import { bandsThrough } from "./curve.ts";

export function pretendBackend(): Backend {
  const q = new URLSearchParams(location.search);
  const found: Headphone[] = [
    { id: 1, name: "JBL Live 770NC", by: "Rtings", form: "over-ear" },
    { id: 2, name: "JBL Live 770NC (ANC on)", by: "Filk", form: "over-ear" },
    { id: 3, name: "JBL Live 770NC (passive)", by: "Filk", form: "over-ear" },
    { id: 4, name: "JBL Live 700BT", by: "Rtings", form: "over-ear" },
    { id: 5, name: "Sony WH-1000XM5", by: "Oratory1990", form: "over-ear" },
    { id: 8, name: "Sony WH-1000XM4", by: "Oratory1990", form: "over-ear" },
    { id: 9, name: "Sony WF-1000XM5", by: "Rtings", form: "in-ear" },
    { id: 10, name: "Sony WH-CH720N", by: "Rtings", form: "over-ear" },
    { id: 6, name: "Apple AirPods Pro 2", by: "Crinacle", form: "in-ear" },
    { id: 7, name: "Sennheiser HD 600", by: "Oratory1990", form: "over-ear" },
  ];
  const level = Number(q.get("level") ?? 150);
  const view: View = {
    device: q.get("device") ?? "BenQ GW2490T (NVIDIA High Definition Audio)",
    level,
    muted: q.has("muted"),
    mode: (q.get("mode") ?? "laptop") as Mode,
    night: q.has("night"),
    paused: q.has("paused"),
    status: {
      ok: !q.has("problem"),
      text: q.get("problem") ?? q.get("status") ?? "Active",
      fix: q.get("fix"),
    },
    autostart: q.has("autostart"),
    shortcuts: true,
    show_hint: q.has("hint"),
    apps: q.has("noapps")
      ? []
      : [
          { id: "discord.exe", name: "Discord", level: 60, own: true, playing: true },
          { id: "chrome.exe", name: "Google Chrome", level: 300, own: true, playing: true },
          { id: "spotify.exe", name: "Spotify", level, own: false, playing: false },
          { id: "system sounds", name: "Windows sounds", level, own: false, playing: false },
        ],
    tuning: q.has("tuned") ? { name: "JBL Live 770NC (ANC on)", by: "Filk" } : null,
    guess: q.has("guess") ? (found.find((h) => h.name.toLowerCase().includes(q.get("guess")!)) ?? null) : null,
    equalizer: {
      on: q.has("eq"),
      bands: bandsThrough(q.has("eq") ? [7, 5.5, 3, 0, -2, -1.5, 0, 2.5, 4, 3] : Array(10).fill(0)),
    },
    curves: q.has("eq") ? [{ name: "Warm", bands: bandsThrough([5, 4, 2, 0, 0, 0, 0, -1, -2, -3]) }] : [],
    hearing: {
      headphones: true,
      week: Number(q.get("week") ?? 0.34),
      hours: 12.5,
      protect: q.has("protect"),
      eased_db: Number(q.get("eased") ?? 0),
    },
    theme: (q.get("theme") ?? "system") as Theme,
    find_updates: true,
    update: {
      version: q.get("update"),
      step: (q.get("step") ?? "ready") as View["update"]["step"],
      percent: Number(q.get("percent") ?? 0),
      later: false,
      look: (q.get("look") ?? "done") as View["update"]["look"],
      is_new: q.has("new"),
    },
    version: "1.0.0",
  };
  let react = (_: View) => {};
  const change = (with_: Partial<View>) => {
    Object.assign(view, with_);
    react({ ...view });
  };
  const pausing: Partial<View> = {
    paused: true,
    status: { ok: false, text: "Paused, sound plays as recorded", fix: "Resume" },
  };
  const awake = (): Partial<View> =>
    view.paused ? { paused: false, status: { ok: true, text: "Active", fix: null } } : {};
  if (view.paused) Object.assign(view, pausing);
  const answers: Record<string, (a: any) => unknown> = {
    get_view: () => ({ ...view }),
    set_level: (a) => change({ ...awake(), level: a.level, muted: false }),
    set_muted: (a) => change({ ...awake(), muted: a.muted }),
    set_paused: (a) => change(a.paused ? pausing : awake()),
    set_mode: (a) => change({ mode: a.mode }),
    set_night: (a) => change({ night: a.night }),
    set_app_level: (a) =>
      change({
        ...awake(),
        apps: view.apps.map((p) =>
          p.id === a.id ? { ...p, own: a.level !== null, level: a.level ?? view.level } : p,
        ),
      }),
    find_headphones: (a) => {
      const words = a.query.toLowerCase().split(/\s+/);
      return a.query.trim() ? found.filter((h) => words.every((w: string) => h.name.toLowerCase().includes(w))) : [];
    },
    set_tuning: (a) => {
      const h = found.find((h) => h.id === a.id);
      change({ tuning: h ? { name: h.name, by: h.by } : null });
    },
    set_equalizer: (a) => change({ equalizer: a.equalizer }),
    keep_curve: (a) =>
      change({ curves: [...view.curves, { name: a.name, bands: view.equalizer.bands }] }),
    drop_curve: (a) => change({ curves: view.curves.filter((c) => c.name !== a.name) }),
    set_protect: (a) => change({ hearing: { ...view.hearing, protect: a.on } }),
    set_autostart: (a) => change({ autostart: a.on }),
    set_shortcuts: (a) => change({ shortcuts: a.on }),
    set_find_updates: (a) => change({ find_updates: a.on }),
    update_later: () => change({ update: { ...view.update, later: true, is_new: false } }),
    set_theme: (a) => change({ theme: a.theme }),
    solve: () => change({ paused: false, status: { ok: true, text: "Active", fix: null } }),
    hint_seen: () => change({ show_hint: false }),
  };
  return {
    call: async (name, args) => answers[name]?.(args) as never,
    onView: async (f) => (react = f),
  };
}
