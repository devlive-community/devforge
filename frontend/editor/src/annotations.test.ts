import assert from "node:assert/strict";
import { test } from "node:test";

import { annotationMarkers } from "./annotations.ts";

const starts = (line: number) => (line - 1) * 10;

test("a run of lines with one key shows its text once and runs alternate shades", () => {
  const set = annotationMarkers(
    [
      { line: 2, text: "b", key: "y" },
      { line: 1, text: "a", key: "x" },
      { line: 3, text: "b", key: "y" },
      { line: 4, text: "a", key: "x" },
      { line: 9, text: "out" },
    ],
    4,
    starts,
  );
  const seen: { from: number; first: boolean; shade: boolean }[] = [];
  set.between(0, 100, (from, _to, marker) => {
    const m = marker as unknown as { first: boolean; shade: boolean };
    seen.push({ from, first: m.first, shade: m.shade });
  });
  assert.deepEqual(seen, [
    { from: 0, first: true, shade: false },
    { from: 10, first: true, shade: true },
    { from: 20, first: false, shade: true },
    { from: 30, first: true, shade: false },
  ]);
});
