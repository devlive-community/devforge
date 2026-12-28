import assert from "node:assert/strict";
import { test } from "node:test";

import { doubleShiftDetector } from "./doubleShift.ts";

test("clicks between the presses are no double press", () => {
  const press = doubleShiftDetector(350);
  press("Shift", 0, false);
  press("pointerdown", 50, false);
  assert.equal(press("Shift", 200, false), false);
});

test("two quick Shift presses fire once", () => {
  const press = doubleShiftDetector(350);
  assert.equal(press("Shift", 0, false), false);
  assert.equal(press("Shift", 200, false), true);
  assert.equal(press("Shift", 300, false), false, "a third press starts over");
});

test("slow presses, held keys and other keys in between do not fire", () => {
  const press = doubleShiftDetector(350);
  press("Shift", 0, false);
  assert.equal(press("Shift", 500, false), false);
  press("Shift", 1000, false);
  assert.equal(press("Shift", 1100, true), false, "holding Shift repeats");
  press("Shift", 2000, false);
  press("a", 2100, false);
  assert.equal(press("Shift", 2200, false), false, "Shift+A is typing");
});
