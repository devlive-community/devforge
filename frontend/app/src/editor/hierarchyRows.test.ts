import assert from "node:assert/strict";
import { test } from "node:test";

import type { HierarchyItem } from "@devforge/editor";

import { hierarchyRows, parentKey, rowTarget } from "./hierarchyRows.ts";

const at = (line: number) => ({ path: "/a/A.java", range: { start: { line, character: 0 }, end: { line, character: 1 } } });
const item = (name: string, line: number, extra: Partial<HierarchyItem> = {}): HierarchyItem => ({
  name,
  kind: "class",
  provider: "p",
  data: null,
  target: at(line),
  ...extra,
});

test("open nodes show what is known under them, a node known empty is a leaf", () => {
  const roots = [item("List", 0)];
  const shown = (expanded: string[], children: Parameters<typeof hierarchyRows>[2]) =>
    hierarchyRows(roots, new Set(expanded), children).map((r) => `${"  ".repeat(r.depth)}${r.item.name}:${r.state}`);
  assert.deepEqual(shown([], {}), ["List:collapsed"]);
  assert.deepEqual(shown(["0"], { "0": "loading" }), ["List:loading"]);
  assert.deepEqual(shown(["0"], { "0": [item("ArrayList", 1), item("LinkedList", 2)], "0/1": [] }), [
    "List:expanded",
    "  ArrayList:collapsed",
    "  LinkedList:leaf",
  ]);
  assert.deepEqual(shown(["0"], { "0": "failed" }), ["List:failed"]);
});

test("a recursive call opens no further than itself", () => {
  const run = item("run", 3);
  const rows = hierarchyRows([run], new Set(["0", "0/0"]), { "0": [run], "0/0": [run] });
  assert.deepEqual(
    rows.map((r) => [r.key, r.depth]),
    [
      ["0", 0],
      ["0/0", 1],
    ],
  );
});

test("keys find their parents; a call opens at the call", () => {
  assert.equal(parentKey("0/2/1"), "0/2");
  assert.equal(parentKey("3"), null);
  assert.equal(rowTarget(item("caller", 4, { calls: [at(9)] }))?.range.start.line, 9);
  assert.equal(rowTarget(item("Type", 4))?.range.start.line, 4);
});
