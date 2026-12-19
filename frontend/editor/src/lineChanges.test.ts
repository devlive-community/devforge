import assert from "node:assert/strict";
import { test } from "node:test";

import { baseLines, changesIn, lineChanges, rollback, staged, type TextEdit } from "./lineChanges.ts";

const apply = (text: string, edit: TextEdit) => text.slice(0, edit.from) + edit.insert + text.slice(edit.to);

test("changes are named by what they did to the base", () => {
  const base = "a\nb\nc\nd\n";
  const text = "a\nB\nc\nnew\nd\n";
  assert.deepEqual(lineChanges(base, text), [
    { kind: "modified", from: 1, to: 2, baseFrom: 1, baseTo: 2 },
    { kind: "added", from: 3, to: 4, baseFrom: 3, baseTo: 3 },
  ]);
  assert.deepEqual(lineChanges(base, "a\nd\n"), [{ kind: "deleted", from: 1, to: 1, baseFrom: 1, baseTo: 3 }]);
  assert.deepEqual(lineChanges(base, base), []);
});

test("other line breaks and a missing last one change nothing", () => {
  assert.deepEqual(lineChanges("a\nb\n", "a\r\nb"), []);
});

test("a change goes back to what the base had", () => {
  const base = "a\nb\nc\nd\n";
  for (const text of ["a\nB\nc\nd\n", "a\nb\nc\nnew\nd\n", "a\nd\n", "x\nb\nc\nd\n", "a\nb\nc\nd\nmore\n", "a\nb\n"]) {
    const changes = lineChanges(base, text);
    assert.equal(changes.length, 1, text);
    assert.equal(apply(text, rollback(base, text, changes[0]!)), base, text);
  }
});

test("rolling back keeps the text's own line breaks and its missing last one", () => {
  assert.equal(apply("a\r\nB\r\n", rollback("a\nb\n", "a\r\nB\r\n", lineChanges("a\nb\n", "a\r\nB\r\n")[0]!)), "a\r\nb\r\n");
  const text = "a\nb";
  const base = "a\nb\nc\n";
  assert.equal(apply(text, rollback(base, text, lineChanges(base, text)[0]!)), "a\nb\nc");
});

test("staging a change takes only it into the base", () => {
  const base = "a\nb\nc\nd\n";
  const text = "a\nB\nc\nnew\nd\n";
  const [first, second] = lineChanges(base, text);
  assert.equal(staged(base, text, first!), "a\nB\nc\nd\n");
  assert.equal(staged(base, text, second!), "a\nb\nc\nnew\nd\n");
  assert.equal(staged(base, "a\nd\n", lineChanges(base, "a\nd\n")[0]!), "a\nd\n");
  // At the end, without a last line break: the base's text keeps going on lines of its own.
  assert.equal(staged("a\n", "a\nb", lineChanges("a\n", "a\nb")[0]!), "a\nb");
});

test("the base's lines and the changes on lines are found", () => {
  const base = "a\nb\nc\nd\n";
  const changes = lineChanges(base, "a\nB\nc\nd\n");
  assert.deepEqual(baseLines(base, changes[0]!), ["b"]);
  assert.equal(changesIn(changes, 1, 1).length, 1);
  assert.equal(changesIn(changes, 2, 3).length, 0);
  const deleted = lineChanges(base, "a\nd\n");
  assert.equal(changesIn(deleted, 0, 0).length, 1);
  assert.equal(changesIn(deleted, 1, 1).length, 1);
  assert.equal(changesIn(deleted, 2, 2).length, 0);
});
