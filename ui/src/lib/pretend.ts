import type { Backend, Mode, View } from "./backend.ts";

export function pretendBackend(): Backend {
  const q = new URLSearchParams(location.search);
  const view: View = {
    device: q.get("device") ?? "BenQ GW2490T (NVIDIA High Definition Audio)",
    level: Number(q.get("level") ?? 150),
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
    version: "0.5.0",
  };
  let react = (_: View) => {};
  const change = (with_: Partial<View>) => {
    Object.assign(view, with_);
    react({ ...view });
  };
  const answers: Record<string, (a: any) => unknown> = {
    get_view: () => ({ ...view }),
    set_level: (a) => change({ level: a.level, muted: false }),
    set_muted: (a) => change({ muted: a.muted }),
    set_mode: (a) => change({ mode: a.mode }),
    set_night: (a) => change({ night: a.night }),
    set_autostart: (a) => change({ autostart: a.on }),
    set_shortcuts: (a) => change({ shortcuts: a.on }),
    solve: () => change({ paused: false, status: { ok: true, text: "Active", fix: null } }),
    hint_seen: () => change({ show_hint: false }),
  };
  return {
    call: async (name, args) => answers[name]?.(args) as never,
    onView: async (f) => (react = f),
  };
}
