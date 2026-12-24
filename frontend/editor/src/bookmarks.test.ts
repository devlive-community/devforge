import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState, Text } from "@codemirror/state";

import { bookmarks, currentBookmarks, placeOf, setBookmarks } from "./bookmarks.ts";

const state = (doc: string, marks: { line: number; text: string }[]) =>
  EditorState.create({ doc, extensions: bookmarks(() => {}) }).update({ effects: setBookmarks.of(marks) }).state;

test("bookmarks move with their code", () => {
  const s = state("a\nb\nc", [{ line: 2, text: "b" }]);
  const moved = s.update({ changes: { from: 0, insert: "new\n" } }).state;
  assert.deepEqual(currentBookmarks(moved), [{ line: 3, text: "b" }]);
  const pushed = s.update({ changes: { from: 2, insert: "x\n" } }).state;
  assert.deepEqual(currentBookmarks(pushed), [{ line: 3, text: "b" }]);
});

test("a bookmark is found again by its text", () => {
  const doc = Text.of(["one", "  two", "three", "two"]);
  assert.equal(placeOf(doc, { line: 1, text: "two" }), 2);
  assert.equal(placeOf(doc, { line: 3, text: "gone" }), 3);
  assert.equal(placeOf(doc, { line: 9, text: "gone" }), null);
  assert.equal(placeOf(doc, { line: 9, text: "three" }), 3);
});

test("two bookmarks that end on one line are one", () => {
  const s = state("a\nb\nc", [{ line: 2, text: "b" }, { line: 3, text: "c" }]);
  const joined = s.update({ changes: { from: 2, to: 4 } }).state;
  assert.deepEqual(currentBookmarks(joined), [{ line: 2, text: "c" }]);
});
