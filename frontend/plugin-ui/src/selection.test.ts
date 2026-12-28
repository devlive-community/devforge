import assert from "node:assert/strict";
import { test } from "node:test";

import { NOTHING, pressed, range, toggled } from "./selection.ts";

const rows = ["a", "b", "c", "d"];

test("a range goes from where it began in either direction", () => {
  assert.deepEqual([...range(rows, "b", 3)], ["b", "c", "d"]);
  assert.deepEqual([...range(rows, "c", 0)], ["a", "b", "c"]);
  assert.deepEqual([...range(rows, "gone", 1)], ["b"]);
});

test("a row is taken in and out, one always staying", () => {
  const both = toggled(rows, NOTHING, 0, 2);
  assert.deepEqual([both.active, [...both.others]], [2, ["a", "c"]]);
  const one = toggled(rows, { others: both.others, anchor: null }, 2, 2);
  assert.deepEqual([one.active, [...one.others]], [0, ["a"]]);
  const still = toggled(rows, { others: one.others, anchor: null }, 0, 0);
  assert.deepEqual([still.active, [...still.others]], [0, ["a"]]);
});

test("keys are the system's", () => {
  const keys = { "Mod+c": 1, Delete: 2 };
  const press = (key: string, more = {}) => ({ key, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...more });
  assert.equal(pressed(keys, press("c", { metaKey: true }), true), 1);
  assert.equal(pressed(keys, press("c", { ctrlKey: true }), true), undefined);
  assert.equal(pressed(keys, press("C", { ctrlKey: true }), false), 1);
  assert.equal(pressed(keys, press("c"), false), undefined);
  assert.equal(pressed(keys, press("Backspace"), true), 2);
  assert.equal(pressed(keys, press("Backspace"), false), undefined);
});
