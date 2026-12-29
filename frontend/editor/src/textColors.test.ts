import assert from "node:assert/strict";
import { test } from "node:test";

import { flat } from "./textColors.ts";

test("stretches that overlap are cut into ones that do not", () => {
  const ranges = [
    { from: 2, to: 8, classes: "type" },
    { from: 4, to: 6, classes: "deprecated" },
    { from: 8, to: 9, classes: "type" },
    { from: 8, to: 9, classes: "type" },
  ];
  assert.deepEqual(flat(ranges, 0, 12), [
    { from: 2, to: 4, classes: "type" },
    { from: 4, to: 6, classes: "type deprecated" },
    { from: 6, to: 9, classes: "type" },
  ]);
  assert.deepEqual(flat([], 0, 5), []);
});
