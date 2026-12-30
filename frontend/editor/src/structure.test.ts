import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet } from "@codemirror/state";

import {
  editorOutline,
  editorStructure,
  foldAt,
  grow,
  highlightList,
  outlinePath,
  mapStructure,
  pairAt,
  pairMarks,
  placeOf,
  samePath,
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
  highlights: null,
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

test("a pair whose text is deleted has no marks", () => {
  const structure = { folds: [], outline: [], ranges: [], pairs: params().pairs };
  assert.equal(pairMarks(structure.pairs, 1).size, 2);
  const all = mapStructure(structure, ChangeSet.of({ from: 0, to: 15 }, 15));
  assert.equal(pairMarks(all.pairs, 0).size, 0);
  const closing = mapStructure(structure, ChangeSet.of({ from: 11, to: 15 }, 15));
  assert.equal(pairMarks(closing.pairs, 1).size, 1, "the name that is left");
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

test("an outline of its own is mapped the same way, the places of its names too", () => {
  const node = { detail: null, kind: "class", children: [] };
  const nodes = [
    { ...node, name: "a", from: 0, to: 15, at: 4 },
    { ...node, name: "past the end", from: 12, to: 20 },
  ];
  const mapped = editorOutline(nodes, ChangeSet.of([{ from: 2, insert: "xx" }], 15));
  assert.deepEqual(mapped.map(({ name, from, to }) => [name, from, to]), [["a", 0, 17]]);
  assert.equal(placeOf(mapped[0]!), 6);
  assert.equal(placeOf(nodes[1]!), 12, "a node that does not say begins with its name");
});

test("highlights arrive as flat ranges per style and become a layer's list", () => {
  assert.deepEqual(highlightList(null), []);
  assert.deepEqual(
    highlightList([
      { style: "keyword", spans: [0, 5, 12, 15] },
      { style: "number", spans: [20, 21, 30] },
    ]),
    [
      { from: 0, to: 5, style: "keyword" },
      { from: 12, to: 15, style: "keyword" },
      { from: 20, to: 21, style: "number" },
    ],
  );
});

test("the outline path holds the nodes around a position, outermost first", () => {
  const outline = params().outline ?? [];
  assert.deepEqual(outlinePath(outline, 8).map((n) => n.name), ["a", "b"]);
  assert.deepEqual(outlinePath(outline, 12).map((n) => n.name), ["a"]);
  assert.deepEqual(outlinePath(outline, 40), []);
  assert.equal(samePath(outlinePath(outline, 7), outlinePath(outline, 9)), true);
  assert.equal(samePath(outlinePath(outline, 7), outlinePath(outline, 12)), false);
});
