import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState } from "@codemirror/state";

import { stateMarks } from "./overview.ts";
import { notesOf, todoNotes, todoNotesOf } from "./todoNotes.ts";

const PATTERN = "\\bTODO\\b|\\bFIXME\\b";

test("whole words are found, as the list of notes finds them", () => {
  assert.deepEqual(notesOf("// TODO a FIXME\nTODOS todo", PATTERN), [
    { from: 3, to: 7 },
    { from: 10, to: 15 },
  ]);
  assert.deepEqual(notesOf("TODO", ""), []);
});

test("notes follow the text and are marked beside it", () => {
  let state = EditorState.create({ doc: "// TODO a", extensions: todoNotes(PATTERN) });
  assert.deepEqual(stateMarks(state), [{ kind: "note", from: 3, to: 7 }]);
  const before = todoNotesOf(state);
  state = state.update({ selection: { anchor: 2 } }).state;
  assert.equal(todoNotesOf(state), before);
  state = state.update({ changes: { from: 0, insert: "FIXME " } }).state;
  assert.deepEqual(todoNotesOf(state).map((note) => note.from), [0, 9]);
  assert.deepEqual(todoNotesOf(EditorState.create({ doc: "TODO" })), []);
});
