import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState } from "@codemirror/state";

import { breakpointKind, breakpoints, currentBreakpoints, setBreakpoints, toggleLine } from "./breakpoints.ts";

const state = () =>
  EditorState.create({
    doc: "one\ntwo\nthree\nfour",
    extensions: breakpoints({ onChange: () => {} }),
  }).update({
    effects: setBreakpoints.of([
      { line: 3, enabled: true, condition: "x > 1" },
      { line: 2, enabled: false },
      { line: 9, enabled: true },
    ]),
  }).state;

const lines = (s: EditorState) => currentBreakpoints(s).map((b) => b.line);

test("breakpoints are kept on their lines, sorted, and those past the end are left out", () => {
  const s = state();
  assert.deepEqual(lines(s), [2, 3]);
  assert.equal(currentBreakpoints(s)[1]?.condition, "x > 1");
});

test("edits move breakpoints with their code", () => {
  const s = state();
  // A new line typed at the start of line 2 pushes both down.
  const typed = s.update({ changes: { from: s.doc.line(2).from, insert: "zero\n" } }).state;
  assert.deepEqual(lines(typed), [3, 4]);
  // Deleting line 2 with its breakpoint leaves one breakpoint per line.
  const line2 = s.doc.line(2);
  const deleted = s.update({ changes: { from: line2.from, to: line2.to + 1 } }).state;
  assert.deepEqual(lines(deleted), [2]);
});

test("toggling a line adds a breakpoint there or takes its own away", () => {
  const s = state();
  const added = s.update({ effects: toggleLine.of(4) }).state;
  assert.deepEqual(lines(added), [2, 3, 4]);
  const removed = added.update({ effects: toggleLine.of(3) }).state;
  assert.deepEqual(lines(removed), [2, 4]);
  // What was set on the others stays.
  assert.equal(currentBreakpoints(removed)[0]?.enabled, false);
});

test("a breakpoint's mark says what it is", () => {
  assert.equal(breakpointKind({ line: 1, enabled: false, condition: "c" }), "disabled");
  assert.equal(breakpointKind({ line: 1, enabled: true, verified: false }), "invalid");
  assert.equal(breakpointKind({ line: 1, enabled: true, logMessage: "hi", condition: "c" }), "log");
  assert.equal(breakpointKind({ line: 1, enabled: true, condition: "c" }), "conditional");
  assert.equal(breakpointKind({ line: 1, enabled: true, verified: true }), "plain");
});
