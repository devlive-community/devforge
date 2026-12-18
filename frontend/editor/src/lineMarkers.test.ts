import assert from "node:assert/strict";
import { test } from "node:test";

import { lineMarkerSet, type LineMarkerInfo } from "./lineMarkers.ts";

const target = { path: "/p/B.java", range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } } };
const marker = (line: number, targets = [target]): LineMarkerInfo => ({ line, icon: "leaf", plugin: "p", tooltip: "t", params: {}, targets });
const handlers = { tooltip: () => "", open: () => {} };

test("markers of one line share its gutter element; ones with no place or off the text are left out", () => {
  const set = lineMarkerSet([marker(3), marker(1), marker(3), marker(2, []), marker(9)], handlers, 5, (line) => (line - 1) * 10);
  const found: { from: number; count: number }[] = [];
  set.between(0, 100, (from, _to, value) => {
    found.push({ from, count: (value as unknown as { markers: LineMarkerInfo[] }).markers.length });
  });
  assert.deepEqual(found, [
    { from: 0, count: 1 },
    { from: 20, count: 2 },
  ]);
});
