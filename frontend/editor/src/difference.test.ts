import assert from "node:assert/strict";
import { test } from "node:test";

import { textDifference } from "./difference.ts";

test("the same text needs no change", () => {
  assert.equal(textDifference("class A {}", "class A {}"), null);
});

test("only the part between the common start and end is replaced", () => {
  assert.deepEqual(textDifference("int a = 1;\nint b = 2;\n", "int a = 1;\nint b = 3;\n"), {
    from: 19,
    to: 20,
    insert: "3",
  });
});

test("text added or removed at either end", () => {
  assert.deepEqual(textDifference("abc", "abcdef"), { from: 3, to: 3, insert: "def" });
  assert.deepEqual(textDifference("xyzabc", "abc"), { from: 0, to: 3, insert: "" });
  assert.deepEqual(textDifference("", "abc"), { from: 0, to: 0, insert: "abc" });
});

test("a repeated run is not counted twice", () => {
  assert.deepEqual(textDifference("aaa", "aa"), { from: 2, to: 3, insert: "" });
  assert.deepEqual(textDifference("aa", "aaa"), { from: 2, to: 2, insert: "a" });
});
