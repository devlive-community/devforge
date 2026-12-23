import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet } from "@codemirror/state";

import { admission, highlightClass, highlightMarks, mapLayer, type LayerParams } from "./decorations.ts";

const layer = (highlights: [number, number][], diagnostics: [number, number][] = []): LayerParams => ({
  id: 1,
  layer: "java",
  version: 3,
  highlights: highlights.map(([from, to]) => ({ from, to, style: "keyword" })),
  diagnostics: diagnostics.map(([from, to]) => ({ from, to, severity: "error", message: "m", source: null, code: null })),
});

test("a layer shows at its version, waits for a newer one and is dropped when old", () => {
  assert.equal(admission(3, 3), "show");
  assert.equal(admission(4, 3), "wait");
  assert.equal(admission(2, 3), "drop");
});

test("maps ranges over typing the core has not seen", () => {
  // The core's text is "class Foo {}" (12 units); the user typed "public " at 0 and deleted "Foo".
  const local = ChangeSet.of(
    [
      { from: 0, insert: "public " },
      { from: 6, to: 9 },
    ],
    12,
  );
  const mapped = mapLayer(layer([[0, 5], [6, 9]], [[6, 9]]), local);
  assert.deepEqual(
    mapped.highlights.map((h) => [h.from, h.to]),
    [[7, 12]],
    "the highlight on the deleted name disappears",
  );
  assert.deepEqual(
    mapped.diagnostics.map((d) => [d.from, d.to]),
    [[13, 13]],
    "a diagnostic on deleted text shrinks to a point",
  );
});

test("keeps ranges as they are without local changes and drops impossible ones", () => {
  const plain = mapLayer(layer([[0, 5]]), null);
  assert.deepEqual(plain.highlights.map((h) => [h.from, h.to]), [[0, 5]]);
  const local = ChangeSet.empty(4);
  const out = mapLayer(layer([[2, 9], [3, 1]]), local);
  assert.equal(out.highlights.length, 0);
});

test("names highlight classes safely", () => {
  assert.equal(highlightClass("keyword"), "cm-df-hl-keyword");
  assert.equal(highlightClass("Type.Param<x>"), "cm-df-hl-type-param-x-");
});

test("a highlight whose text was deleted before it came is left out", () => {
  const deleted = ChangeSet.of([{ from: 6, to: 9 }], 12);
  const { highlights } = mapLayer(layer([[0, 5], [6, 9]]), deleted);
  assert.equal(highlightMarks(highlights).size, 1);
});
