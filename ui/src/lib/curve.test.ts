import assert from "node:assert/strict";
import { test } from "node:test";
import { bandsThrough, POINTS, pointsOf, response } from "./curve.ts";

test("the formulas agree with those of the sound engine", () => {
  // Values worked out by its tests: full gain at the center of a bell and at the end of a shelf,
  // half of it at the corner.
  const near = (a: number, b: number) => assert.ok(Math.abs(a - b) < 0.1, `${a} instead of ${b}`);
  near(response([{ shape: "bell", hz: 1000, db: 6, q: 1.4 }], 1000), 6);
  near(response([{ shape: "bell", hz: 1000, db: 6, q: 1.4 }], 20), 0);
  near(response([{ shape: "low_shelf", hz: 105, db: -8, q: 0.7 }], 5), -8);
  near(response([{ shape: "low_shelf", hz: 105, db: -8, q: 0.7 }], 105), -4);
  near(response([{ shape: "low_shelf", hz: 105, db: -8, q: 0.7 }], 5000), 0);
  near(response([{ shape: "high_shelf", hz: 8000, db: 5, q: 0.7 }], 8000), 2.5);
  near(response([{ shape: "high_shelf", hz: 8000, db: 5, q: 0.7 }], 100), 0);
});

test("the curve goes through what was drawn", () => {
  const curves = [
    POINTS.map(() => 0),
    POINTS.map(() => 6),
    POINTS.map((_, i) => 8 - i * 1.6),
    [0, 0, 0, 0, 10, 0, 0, 0, 0, 0],
    [12, 9, 4, 0, -3, -3, 0, 3, 6, 8],
  ];
  for (const drawn of curves) {
    const got = pointsOf(bandsThrough(drawn));
    drawn.forEach((want, i) => {
      assert.ok(Math.abs(got[i] - want) < 0.3, `${drawn} at ${POINTS[i]} Hz: ${got[i].toFixed(2)}`);
    });
  }
});

test("no curve leads to extreme bands", () => {
  const zigzag = POINTS.map((_, i) => (i % 2 ? 12 : -12));
  assert.ok(bandsThrough(zigzag).every((b) => Math.abs(b.db) <= 24));
});
