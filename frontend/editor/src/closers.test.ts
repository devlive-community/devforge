import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState } from "@codemirror/state";

import { completionClosers, goesOver } from "./closers.ts";

/** A line on which `println` was completed. */
function completed(insert: string, cursor: number): EditorState {
  const state = EditorState.create({ doc: "out.pri\nnext", selection: { anchor: 7 }, extensions: completionClosers() });
  return state.update({
    changes: { from: 4, to: 7, insert },
    selection: { anchor: 4 + cursor },
    userEvent: "input.complete",
  }).state;
}

test("the end a completion wrote is gone over as it is typed", () => {
  let state = completed("println();", 8);
  assert.equal(goesOver(state, ")"), true);
  assert.equal(goesOver(state, ";"), false, "not what comes first");
  state = state.update({ changes: { from: 12, insert: "x" }, selection: { anchor: 13 }, userEvent: "input.type" }).state;
  assert.equal(goesOver(state, ")"), true, "after the argument");
  state = state.update({ selection: { anchor: 14 } }).state;
  assert.equal(goesOver(state, ";"), true);
  state = state.update({ selection: { anchor: 15 } }).state;
  assert.equal(goesOver(state, ";"), false);
});

test("what the user left or wrote is typed as ever", () => {
  assert.equal(goesOver(completed("println", 7), ")"), false);
  const left = completed("println()", 8).update({ selection: { anchor: 16 } }).state;
  assert.equal(goesOver(left.update({ selection: { anchor: 12 } }).state, ")"), false);
});

test("an argument completed as well leaves the end around it", () => {
  let state = completed("println();", 8);
  state = state.update({ changes: { from: 12, insert: "sub()" }, selection: { anchor: 16 }, userEvent: "input.complete" }).state;
  assert.equal(goesOver(state, ")"), true, "the argument's own");
  state = state.update({ selection: { anchor: 17 } }).state;
  assert.equal(goesOver(state, ")"), true, "the one around it");
  state = state.update({ selection: { anchor: 18 } }).state;
  assert.equal(goesOver(state, ";"), true);
  // One without arguments has no end of its own.
  state = completed("println();", 8);
  state = state.update({ changes: { from: 12, insert: "size()" }, selection: { anchor: 18 }, userEvent: "input.complete" }).state;
  assert.equal(goesOver(state, ")"), true);
});
