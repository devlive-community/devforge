import assert from "node:assert/strict";
import { test } from "node:test";

import { coverageSet } from "./coverage.ts";

test("each line with code has a bar; ones off the text are left out", () => {
  const titles = { covered: "ran", partly: "in part", missed: "did not" };
  const set = coverageSet({ covered: [3, 1], partly: [2], missed: [4, 9] }, titles, 4, (line) => (line - 1) * 10);
  const found: [number, string][] = [];
  set.between(0, 100, (from, _to, mark) => {
    found.push([from, (mark as unknown as { kind: string }).kind]);
  });
  assert.deepEqual(found, [
    [0, "covered"],
    [10, "partly"],
    [20, "covered"],
    [30, "missed"],
  ]);
});
