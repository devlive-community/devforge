import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState } from "@codemirror/state";

import { lineNote, lineNotes, setLineNotes } from "./lineNotes.ts";

const source = { ask: async () => null, settled: async () => 0, version: () => 0 };

function start(): EditorState {
  const state = EditorState.create({ doc: "one\ntwo\nthree\n", extensions: lineNotes(source, () => {}) });
  const lines = [
    { line: 1, text: "", inline: "Ann" },
    { line: 2, text: "", inline: "Bo", tooltip: "why" },
    { line: 3, text: "" },
    { line: 9, text: "", inline: "out" },
  ];
  return state.update({ effects: setLineNotes.of(lines) }).state;
}

const all = (state: EditorState) =>
  Array.from({ length: state.doc.lines }, (_, n) => lineNote(state, state.doc.line(n + 1).from)?.text ?? null);

test("lines have the notes given for them", () => {
  assert.deepEqual(all(start()), ["Ann", "Bo", null, null]);
  assert.equal(lineNote(start(), 4)?.tooltip, "why");
});

test("notes move with their lines and an edited line loses its own", () => {
  const above = start().update({ changes: { from: 0, insert: "zero\n" } }).state;
  assert.equal(all(above).at(2), "Bo");
  const edited = start().update({ changes: { from: 5, insert: "x" } }).state;
  assert.deepEqual(all(edited), ["Ann", null, null, null]);
});
