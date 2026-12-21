import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet } from "@codemirror/state";

import { advanceGhost, nextWordLength, placeSuggestion } from "./inlineCompletion.ts";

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

test("a suggestion goes at the cursor or is an edit elsewhere", () => {
  assert.deepEqual(placeSuggestion({ text: "x;" }, 4, 10), { ghost: { pos: 4, text: "x;" } });
  // An insertion at the cursor is text at the cursor.
  assert.deepEqual(placeSuggestion({ text: "x", from: 4, to: 4 }, 4, 10), { ghost: { pos: 4, text: "x" } });
  assert.deepEqual(placeSuggestion({ text: "y", from: 7, to: 8 }, 4, 10), { edit: { from: 7, to: 8, text: "y" } });
  // A deletion is an edit; nothing, or a range outside the text, is no suggestion.
  assert.deepEqual(placeSuggestion({ text: "", from: 7, to: 8 }, 4, 10), { edit: { from: 7, to: 8, text: "" } });
  assert.equal(placeSuggestion({ text: "" }, 4, 10), null);
  assert.equal(placeSuggestion({ text: "", from: 6, to: 6 }, 4, 10), null);
  assert.equal(placeSuggestion({ text: "y", from: 7, to: 12 }, 4, 10), null);
  assert.equal(placeSuggestion({ text: "y", from: 8, to: 7 }, 4, 10), null);
});
