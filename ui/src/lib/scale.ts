// The level runs from 0 to 500%. The first 100 take up 40% of the way, and higher
// boost milestones (200, 350, 500) are spaced evenly at 60%, 80%, and 100%.

export const MAX = 500;
const NORMAL_SHARE = 0.4;

/** Where the full, normal level sits. */
export const NORMAL = NORMAL_SHARE;

export const MARKS = [500, 350, 200, 100, 50];

/** Level to position, 0 at the quiet end and 1 at the loud end. */
export function position(level: number): number {
  const v = Math.max(0, Math.min(MAX, level));
  if (v <= 100) return (v / 100) * NORMAL_SHARE;
  if (v <= 200) return 0.4 + ((v - 100) / 100) * 0.2;
  if (v <= 350) return 0.6 + ((v - 200) / 150) * 0.2;
  return 0.8 + ((v - 350) / 150) * 0.2;
}

/** Position to level, in whole percent. Holds on to 100 a little, since that is "as recorded". */
export function levelAt(position: number): number {
  const p = Math.min(1, Math.max(0, position));
  if (Math.abs(p - NORMAL_SHARE) < 0.012) return 100;
  if (p <= 0.4) return Math.round((p / 0.4) * 100);
  if (p <= 0.6) return Math.round(100 + ((p - 0.4) / 0.2) * 100);
  if (p <= 0.8) return Math.round(200 + ((p - 0.6) / 0.2) * 150);
  return Math.round(350 + ((p - 0.8) / 0.2) * 150);
}

/** One step louder or quieter. Stops at 100 on the way, so nobody passes it by accident. */
export function step(level: number, by: number): number {
  const next = level + by;
  if ((level < 100 && next > 100) || (level > 100 && next < 100)) return 100;
  return Math.min(MAX, Math.max(0, next));
}

/** What a level does to the sound. Below 100 the engine follows a curve that suits the ear. */
export function decibels(level: number): number {
  return (level < 100 ? 40 : 20) * Math.log10(level / 100);
}

/** The same in words, for what is heard right now. */
export function formatDb(level: number): string {
  if (level <= 0) return "-∞ dB";
  if (level === 100) return "0.0 dB (Unity)";
  const db = decibels(level);
  return `${db > 0 ? "+" : ""}${db.toFixed(1)} dB`;
}
