// The level runs from 0 to 500%. The first 100 take up 40% of the way, because that is where
// small steps matter.

export const MAX = 500;
const NORMAL_SHARE = 0.4;

/** Where the full, normal level sits. */
export const NORMAL = NORMAL_SHARE;

export const MARKS = [500, 350, 200, 100, 50];

/** Level to position, 0 at the quiet end and 1 at the loud end. */
export function position(level: number): number {
  return level <= 100
    ? (level / 100) * NORMAL_SHARE
    : NORMAL_SHARE + ((level - 100) / (MAX - 100)) * (1 - NORMAL_SHARE);
}

/** Position to level, in whole percent. Holds on to 100 a little, since that is "as recorded". */
export function levelAt(position: number): number {
  const p = Math.min(1, Math.max(0, position));
  if (Math.abs(p - NORMAL_SHARE) < 0.012) return 100;
  return Math.round(
    p <= NORMAL_SHARE
      ? (p / NORMAL_SHARE) * 100
      : 100 + ((p - NORMAL_SHARE) / (1 - NORMAL_SHARE)) * (MAX - 100),
  );
}

/** One step louder or quieter. Stops at 100 on the way, so nobody passes it by accident. */
export function step(level: number, by: number): number {
  const next = level + by;
  if ((level < 100 && next > 100) || (level > 100 && next < 100)) return 100;
  return Math.min(MAX, Math.max(0, next));
}

/** The number gets wider and heavier with the level. */
export function voice(level: number): string {
  const t = level / MAX;
  return `"wdth" ${Math.round(62 + 63 * t)}, "wght" ${Math.round(250 + 650 * t)}`;
}
