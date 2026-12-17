// The equalizer curve: draw it at ten points, and the bands are worked out so that it really goes
// through them. The formulas are the ones the sound engine uses.

export type Shape = "bell" | "low_shelf" | "high_shelf";
export interface Band {
  shape: Shape;
  hz: number;
  db: number;
  q: number;
}

export const POINTS = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
export const RANGE = 12;
const RATE = 48_000;

/** One band for each point. The outer ones go on beyond their point, down to 20 Hz and up to 20 kHz. */
function bandAt(i: number, db: number): Band {
  if (i === 0) return { shape: "low_shelf", hz: 45, db, q: 0.7 };
  if (i === POINTS.length - 1) return { shape: "high_shelf", hz: 11_500, db, q: 0.7 };
  return { shape: "bell", hz: POINTS[i], db, q: 1.2 };
}

/** What one band does to a tone, in dB. */
function effect({ shape, hz, db, q }: Band, at: number): number {
  const a = 10 ** (db / 40);
  const w = (2 * Math.PI * hz) / RATE;
  const cos = Math.cos(w);
  const alpha = Math.sin(w) / (2 * q);
  let b: number[], d: number[];
  if (shape === "bell") {
    b = [1 + alpha * a, -2 * cos, 1 - alpha * a];
    d = [1 + alpha / a, -2 * cos, 1 - alpha / a];
  } else {
    const s = shape === "low_shelf" ? 1 : -1;
    const r = 2 * Math.sqrt(a) * alpha;
    const [p, m] = [a + 1, a - 1];
    b = [a * (p - s * m * cos + r), 2 * s * a * (m - s * p * cos), a * (p - s * m * cos - r)];
    d = [p + s * m * cos + r, -2 * s * (m + s * p * cos), p + s * m * cos - r];
  }
  const v = (2 * Math.PI * at) / RATE;
  const power = ([x, y, z]: number[]) =>
    (x + y * Math.cos(v) + z * Math.cos(2 * v)) ** 2 + (y * Math.sin(v) + z * Math.sin(2 * v)) ** 2;
  return 10 * Math.log10(power(b) / power(d));
}

/** The whole curve at a frequency, in dB. */
export const response = (bands: Band[], at: number) =>
  bands.reduce((sum, band) => sum + effect(band, at), 0);

export const pointsOf = (bands: Band[]) => POINTS.map((hz) => response(bands, hz));

/** Solves a x = b. */
function solve(a: number[][], b: number[]): number[] {
  const n = b.length;
  const m = a.map((row, i) => [...row, b[i]]);
  for (let i = 0; i < n; i++) {
    const pivot = m.slice(i).reduce((best, row, k) => (Math.abs(row[i]) > Math.abs(m[best][i]) ? i + k : best), i);
    [m[i], m[pivot]] = [m[pivot], m[i]];
    for (let k = i + 1; k < n; k++) {
      const f = m[k][i] / m[i][i];
      for (let j = i; j <= n; j++) m[k][j] -= f * m[i][j];
    }
  }
  const x = new Array<number>(n).fill(0);
  for (let i = n - 1; i >= 0; i--) {
    x[i] = (m[i][n] - m[i].slice(i + 1, n).reduce((s, v, k) => s + v * x[i + 1 + k], 0)) / m[i][i];
  }
  return x;
}

/** How much each band moves each point. Neighbours overlap, so drawing one point moves others. */
const OVERLAP = POINTS.map((hz) => POINTS.map((_, i) => effect(bandAt(i, 1), hz)));

/** Bands for a curve through these heights. */
export function bandsThrough(points: number[]): Band[] {
  let gains = new Array<number>(POINTS.length).fill(0);
  const build = () => gains.map((db, i) => bandAt(i, Math.round(db * 100) / 100));
  // The overlap changes a little with the gain, so the first answer is close but not exact.
  for (let round = 0; round < 5; round++) {
    const now = pointsOf(build());
    const missing = solve(OVERLAP, points.map((p, i) => p - now[i]));
    gains = gains.map((g, i) => Math.min(24, Math.max(-24, g + missing[i])));
  }
  return build();
}
