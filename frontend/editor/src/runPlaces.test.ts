import assert from "node:assert/strict";
import { test } from "node:test";

import { runPlaceSet, type RunPlace } from "./runPlaces.ts";

const place = (line: number, name: string): RunPlace => ({ line, name, type: "t", tests: false, debuggable: false, coverable: false });

test("places of one line share its icon; ones off the text are left out", () => {
  const handlers = { tooltip: () => "", open: () => {} };
  const set = runPlaceSet([place(2, "a"), place(0, "b"), place(2, "c"), place(5, "d")], handlers, 5, (line) => (line - 1) * 10);
  const found: [number, string[]][] = [];
  set.between(0, 100, (from, _to, icon) => {
    found.push([from, (icon as unknown as { places: RunPlace[] }).places.map((p) => p.name)]);
  });
  assert.deepEqual(found, [
    [0, ["b"]],
    [20, ["a", "c"]],
  ]);
});

test("an icon knows how its places last ended", () => {
  const handlers = { tooltip: () => "", open: () => {}, result: (places: RunPlace[]) => (places[0]?.name === "a" ? ("failed" as const) : null) };
  const set = runPlaceSet([place(0, "a"), place(1, "b")], handlers, 2, (line) => (line - 1) * 10);
  const found: unknown[] = [];
  set.between(0, 100, (_from, _to, icon) => {
    found.push((icon as unknown as { result: unknown }).result);
  });
  assert.deepEqual(found, ["failed", null]);
});
