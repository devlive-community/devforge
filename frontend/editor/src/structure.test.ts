import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet } from "@codemirror/state";

import {
  editorStructure,
  foldAt,
  grow,
  pairAt,
  type StructureParams,
} from "./structure.ts";

const params = (): StructureParams => ({
  id: 1,
  version: 2,
  plugin: "com.example.sample",
  // "<a>\n  <b/>\n</a>": the element folds from line one to the closing tag.
  folds: [{ from: 0, to: 11 }],
  outline: [{ name: "a", detail: null, kind: "element", from: 0, to: 15, children: [{ name: "b", detail: null, kind: "element", from: 6, to: 10, children: [] }] }],
  pairs: [{ open: { from: 1, to: 2 }, close: { from: 13, to: 14 } }],
  ranges: [{ from: 0, to: 15 }, { from: 6, to: 10 }, { from: 99, to: 100 }],
  diagnostics: [],
});

test("a fold starts on its line and hides up to its end", () => {
  assert.deepEqual(foldAt([{ from: 0, to: 11 }], 0, 3), { from: 3, to: 11 });
  assert.equal(foldAt([{ from: 0, to: 2 }], 0, 3), null);
  assert.equal(foldAt([{ from: 0, to: 11 }], 4, 10), null);
  assert.deepEqual(foldAt([{ from: 0, to: 11 }, { from: 1, to: 15 }], 0, 3), { from: 3, to: 15 });
});

test("the innermost pair at the cursor wins", () => {
  const outer = { open: { from: 1, to: 2 }, close: { from: 20, to: 21 } };
  const inner = { open: { from: 1, to: 2 }, close: { from: 10, to: 11 } };
  assert.equal(pairAt([outer, inner], 2), inner);
  assert.equal(pairAt([outer], 20), outer);
  assert.equal(pairAt([outer], 5), null);
});

test("selection grows to the smallest larger range", () => {
  const spans = [{ from: 0, to: 15 }, { from: 6, to: 10 }, { from: 7, to: 8 }];
  assert.deepEqual(grow(spans, 7, 7), { from: 7, to: 8 });
  assert.deepEqual(grow(spans, 7, 8), { from: 6, to: 10 });
  assert.deepEqual(grow(spans, 0, 15), null);
});

test("an answer is cut to the text and mapped over unconfirmed typing", () => {
  const plain = editorStructure(params(), null);
  assert.equal(plain.ranges.length, 3);
  // The core's text has 15 units; the user typed two characters at 0.
  const local = ChangeSet.of([{ from: 0, insert: "  " }], 15);
  const mapped = editorStructure(params(), local);
  assert.deepEqual(mapped.ranges, [{ from: 2, to: 17 }, { from: 8, to: 12 }]);
  assert.deepEqual(mapped.pairs[0]?.close, { from: 15, to: 16 });
  assert.equal(mapped.outline[0]?.children[0]?.from, 8);
});
