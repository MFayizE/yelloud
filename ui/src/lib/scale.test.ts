import assert from "node:assert/strict";
import { test } from "node:test";
import { formatDb, levelAt, position, step } from "./scale.ts";

test("every level survives the way to a position and back", () => {
  for (let level = 0; level <= 500; level++) {
    const back = levelAt(position(level));
    assert.ok(back === level || (back === 100 && Math.abs(level - 100) < 9), `${level} -> ${back}`);
  }
});

test("positions outside the window stay within the range", () => {
  assert.equal(levelAt(-1), 0);
  assert.equal(levelAt(2), 500);
});

test("steps stop at 100 in both directions", () => {
  assert.equal(step(98, 5), 100);
  assert.equal(step(103, -5), 100);
  assert.equal(step(100, 5), 105);
  assert.equal(step(100, -5), 95);
  assert.equal(step(499, 5), 500);
  assert.equal(step(2, -5), 0);
});

test("the reading in decibels is what the engine does", () => {
  assert.equal(formatDb(500), "+14.0 dB");
  assert.equal(formatDb(200), "+6.0 dB");
  assert.equal(formatDb(100), "0.0 dB (Unity)");
  // `strength` in scale.rs: a level of 50 is a quarter of the strength.
  assert.equal(formatDb(50), "-12.0 dB");
  assert.equal(formatDb(0), "-∞ dB");
});
