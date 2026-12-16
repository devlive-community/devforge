import assert from "node:assert/strict";
import { test } from "node:test";

import { allState, chosenIds, initialSelection, memberRows, type GenerateMember } from "./generateRows.ts";

const members: GenerateMember[] = [
  { id: "a", label: "run()", group: "Runnable" },
  { id: "b", label: "toString()", group: "Object", selected: true },
  { id: "c", label: "size", selected: true },
  { id: "d", label: "close()", group: "Runnable" },
];

test("members are listed under their groups, ungrouped ones first", () => {
  assert.deepEqual(
    memberRows(members).map((row) => (row.kind === "group" ? `[${row.label}]` : row.member.id)),
    ["c", "[Runnable]", "a", "d", "[Object]", "b"],
  );
});

test("the members chosen to begin with, and whether all are chosen", () => {
  const selected = initialSelection(members);
  assert.deepEqual([...selected].sort(), ["b", "c"]);
  assert.equal(allState(selected, members), "mixed");
  assert.equal(allState(new Set(), members), false);
  assert.equal(allState(new Set(["a", "b", "c", "d"]), members), true);
  assert.deepEqual(chosenIds(new Set(["b", "a", "c"]), memberRows(members)), ["c", "a", "b"]);
});
