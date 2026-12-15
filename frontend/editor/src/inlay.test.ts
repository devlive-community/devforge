import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState } from "@codemirror/state";

import { hintDecorations, inlayHintsShown } from "./inlay.ts";

test("hints go in text order, a parameter's before the cursor and a type's after it", () => {
  const state = EditorState.create({ doc: "var x = f(1, 2);" });
  const set = hintDecorations(state, [
    { offset: 13, label: "b:", kind: "parameter", padLeft: false, padRight: true },
    { offset: 5, label: ": int", kind: "type", padLeft: false, padRight: false },
    { offset: 10, label: "a:", kind: "parameter", padLeft: false, padRight: true },
    // Outside the text: left out.
    { offset: 99, label: "c:", kind: "parameter", padLeft: false, padRight: false },
  ]);
  const found: [number, number][] = [];
  set.between(0, state.doc.length, (from, _to, value) => {
    found.push([from, value.spec.side as number]);
  });
  assert.deepEqual(found, [
    [5, 1],
    [10, -1],
    [13, -1],
  ]);
});

test("hints show unless the user turned them off", () => {
  assert.equal(EditorState.create({}).facet(inlayHintsShown), true);
  assert.equal(EditorState.create({ extensions: inlayHintsShown.of(false) }).facet(inlayHintsShown), false);
});
