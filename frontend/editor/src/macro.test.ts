import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState, type TransactionSpec } from "@codemirror/state";

import { joined, macroRecording, noteChange, noteCommand, noteUndo, startMacro, stopMacro } from "./macro.ts";

const change = (state: EditorState, spec: TransactionSpec) => state.update(spec);

test("characters typed after each other are one step", () => {
  assert.deepEqual(
    joined([{ kind: "text", text: "a" }, { kind: "text", text: "b" }, { kind: "copy" }, { kind: "text", text: "c" }]),
    [{ kind: "text", text: "ab" }, { kind: "copy" }, { kind: "text", text: "c" }],
  );
});

test("undoing while recording takes the steps back", () => {
  assert.equal(stopMacro(), null);
  startMacro();
  assert.equal(macroRecording(), true);
  const state = EditorState.create({ doc: "x" });
  const typed = change(state, { changes: { from: 1, insert: "a" }, userEvent: "input.type" });
  noteCommand("one");
  noteChange(typed, "input:1");
  noteCommand("two");
  noteChange(typed, "input:2");
  noteCommand("three");
  noteChange(typed, "input:2");
  noteUndo();
  assert.deepEqual(stopMacro(), [{ kind: "command", command: "one" }]);
  assert.equal(macroRecording(), false);
  noteCommand("nothing records it");
  assert.equal(stopMacro(), null);
});

test("a completion is recorded as the text it put in", () => {
  startMacro();
  const state = EditorState.create({ doc: "import a;\nprin", selection: { anchor: 14 } });
  noteChange(
    change(state, {
      changes: [
        { from: 0, insert: "import b;\n" },
        { from: 10, to: 14, insert: "println()" },
      ],
      selection: { anchor: 28 },
      userEvent: "input.complete",
    }),
    null,
  );
  assert.deepEqual(stopMacro(), [{ kind: "replace", before: 4, after: 0, text: "println()", cursor: 8 }]);
});
