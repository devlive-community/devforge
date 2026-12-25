import assert from "node:assert/strict";
import { test } from "node:test";

import { parseDuration } from "../src/duration.js";

test("reads each unit", () => {
  assert.equal(parseDuration("2h"), 7200);
  assert.equal(parseDuration("1h 5m 9s"), 3909);
});

test("reads amounts of several digits", () => {
  assert.equal(parseDuration("45s"), 45);
  assert.equal(parseDuration("1h 30m"), 5400);
});

test("refuses what is no duration", () => {
  for (const text of ["", "soon", "5", "5x", "1h later"]) {
    assert.throws(() => parseDuration(text), undefined, text);
  }
});
