import assert from "node:assert/strict";
import { test } from "node:test";

import { setDiagnostics } from "@codemirror/lint";
import { EditorState } from "@codemirror/state";

import { problemsAt } from "./problems.ts";

test("the problems of a cursor, its line or a selection, the most severe first", () => {
  const start = EditorState.create({ doc: "one two\nthree\nfour" });
  const state = start.update(
    setDiagnostics(start, [
      { from: 0, to: 3, message: "unused", severity: "warning" },
      { from: 4, to: 7, message: "unknown", severity: "error" },
    ]),
  ).state;
  const at = (from: number, to = from) => problemsAt(state, { from, to }).map((p) => p.message);
  assert.deepEqual(at(1), ["unused"], "the one the cursor is in, not another of its line");
  assert.deepEqual(at(9), [], "no problem on the line");
  assert.deepEqual(at(0, 12), ["unknown", "unused"]);
  assert.deepEqual(at(8, 12), []);
  const lone = start.update(setDiagnostics(start, [{ from: 0, to: 3, message: "unused", severity: "warning" }])).state;
  assert.deepEqual(problemsAt(lone, { from: 6, to: 6 }).map((p) => p.message), ["unused"], "elsewhere on its line");
});
