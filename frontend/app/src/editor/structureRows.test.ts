import assert from "node:assert/strict";
import { test } from "node:test";

import type { OutlineNode } from "@devforge/editor";

import { filterRows, flatten } from "./structureRows.ts";

const node = (name: string, from: number, children: OutlineNode[] = [], detail: string | null = null): OutlineNode => ({
  name,
  detail,
  kind: "element",
  from,
  to: from + 1,
  children,
});
const leaf = (name: string, from: number, detail: string | null = null): OutlineNode => node(name, from, [], detail);

test("the outline flattens parents first, with depths", () => {
  const rows = flatten([node("project", 0, [leaf("groupId", 10), node("dependencies", 20, [leaf("dependency", 30, "junit")])])]);
  assert.deepEqual(
    rows.map((r) => [r.name, r.depth, r.from]),
    [
      ["project", 0, 0],
      ["groupId", 1, 10],
      ["dependencies", 1, 20],
      ["dependency", 2, 30],
    ],
  );
});

test("filtering matches names and details ignoring case", () => {
  const rows = flatten([node("project", 0, [leaf("groupId", 10), leaf("dependency", 30, "JUnit")])]);
  assert.deepEqual(filterRows(rows, " group ").map((r) => r.name), ["groupId"]);
  assert.deepEqual(filterRows(rows, "junit").map((r) => r.name), ["dependency"]);
  assert.equal(filterRows(rows, "").length, 3);
});

test("a row leads to the name when the outline says where it is", () => {
  const rows = flatten([{ ...leaf("commented", 0), to: 40, at: 25 }, leaf("plain", 50)]);
  assert.deepEqual(rows.map((r) => r.from), [25, 50]);
});
