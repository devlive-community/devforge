import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet } from "@codemirror/state";

import { advanceGhost, nextWordLength } from "./inlineCompletion.ts";

test("typing what the suggestion begins with keeps the rest", () => {
  const ghost = { pos: 4, text: "return x;" };
  const insert = (at: number, text: string) => ChangeSet.of({ from: at, insert: text }, 20);
  assert.deepEqual(advanceGhost(ghost, insert(4, "ret"), "ret"), { pos: 7, text: "urn x;" });
  // Something else, elsewhere, or the whole of it takes it away.
  assert.equal(advanceGhost(ghost, insert(4, "x"), "x"), null);
  assert.equal(advanceGhost(ghost, insert(2, "r"), "r"), null);
  assert.equal(advanceGhost(ghost, insert(4, "return x;"), "return x;"), null);
  // A deletion inserts nothing.
  assert.equal(advanceGhost(ghost, ChangeSet.of({ from: 3, to: 4 }, 20), ""), null);
});

test("a word at a time takes leading spaces and a word, or one sign", () => {
  assert.equal(nextWordLength("  foo(bar)"), 5);
  assert.equal(nextWordLength("(bar)"), 1);
  assert.equal(nextWordLength("名字 = 1"), 2);
  assert.equal(nextWordLength("   "), 3);
});
