import assert from "node:assert/strict";
import { test } from "node:test";
import { levelAt, position, step, voice } from "./scale.ts";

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

test("the number is narrow and light when quiet, wide and heavy when loud", () => {
  assert.equal(voice(0), '"wdth" 62, "wght" 250');
  assert.equal(voice(500), '"wdth" 125, "wght" 900');
});
