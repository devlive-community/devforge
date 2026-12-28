import assert from "node:assert/strict";
import { test } from "node:test";

import { joined, matching, remembered, summary } from "./history.ts";

test("a text copied again moves to the top, and only so many are kept", () => {
  assert.deepEqual(remembered(["b", "a"], "a"), ["a", "b"]);
  const history = ["a"];
  assert.equal(remembered(history, " \n"), history);
  assert.equal(remembered(history, "a"), history);
  assert.equal(remembered(history, "x".repeat(1_000_001)), history);
  let many: readonly string[] = [];
  for (let i = 0; i < 60; i += 1) many = remembered(many, `t${i}`);
  assert.equal(many.length, 50);
  assert.equal(many[0], "t59");
});

test("the histories of two pages become one", () => {
  assert.deepEqual(joined(["c", "a"], ["b", "a"]), ["c", "a", "b"]);
});

test("texts are found by their words", () => {
  assert.deepEqual(matching(["select one", "Two\nONE"], "one two"), ["Two\nONE"]);
  assert.deepEqual(matching(["a", "b"], " "), ["a", "b"]);
});

test("a text is told by its first line that says something", () => {
  assert.deepEqual(summary("\n  if (a) {\n  }\n"), { line: "if (a) {", lines: 3 });
  assert.deepEqual(summary("one"), { line: "one", lines: 1 });
});
