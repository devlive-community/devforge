import assert from "node:assert/strict";
import { test } from "node:test";

import { Text } from "@codemirror/state";

import { type ConflictSide, findConflicts, sideOf } from "./conflicts.ts";

const text = (value: string) => Text.of(value.split("\n"));

/** `value` with its only conflict resolved. */
function resolved(value: string, side: ConflictSide): string {
  const doc = text(value);
  const [conflict] = findConflicts(doc);
  assert.ok(conflict);
  return doc.sliceString(0, conflict.from) + sideOf(doc, conflict, side) + doc.sliceString(conflict.to);
}

const CONFLICT = "a\n<<<<<<< HEAD\nmine\n=======\nyours\n>>>>>>> topic\nb\n";

test("a side, or both, takes the place of the conflict", () => {
  assert.equal(resolved(CONFLICT, "ours"), "a\nmine\nb\n");
  assert.equal(resolved(CONFLICT, "theirs"), "a\nyours\nb\n");
  assert.equal(resolved(CONFLICT, "both"), "a\nmine\nyours\nb\n");
});

test("the common ancestor belongs to neither side, and a side may be empty", () => {
  const value = "<<<<<<< HEAD\n||||||| 1a2b3c\nold\n=======\nyours\n>>>>>>> topic\nb";
  assert.equal(resolved(value, "ours"), "b");
  assert.equal(resolved(value, "both"), "yours\nb");
});

test("a file that ends with the conflict gets no line it did not have", () => {
  assert.equal(resolved("<<<<<<< HEAD\nmine\n=======\nyours\n>>>>>>> topic", "ours"), "mine");
});

test("only complete conflicts are found", () => {
  assert.equal(findConflicts(text(CONFLICT + CONFLICT)).length, 2);
  assert.equal(findConflicts(text("Title\n=======\ntext\n>>>>>>> quoted")).length, 0);
  assert.equal(findConflicts(text("<<<<<<< HEAD\nmine\n=======\nyours")).length, 0);
  assert.equal(findConflicts(text("cout <<<<<<< x;\n<<<<<<<<< not one")).length, 0);
  // One begun and never ended does not swallow the next.
  assert.deepEqual(findConflicts(text(`<<<<<<< HEAD\nlost\n${CONFLICT}`)).map((c) => c.from), [20]);
});
