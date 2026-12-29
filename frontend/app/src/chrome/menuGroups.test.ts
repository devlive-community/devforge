import assert from "node:assert/strict";
import { test } from "node:test";

import type { MenuEntry } from "@devforge/ui";

import { withGroup } from "./menuGroups.ts";

const ids = (entries: MenuEntry[]) => entries.map((entry) => (entry.kind === "separator" ? "-" : entry.id));

test("added entries go after the first group", () => {
  const entry = (id: string): MenuEntry => ({ kind: "item", id, label: id, onSelect: () => undefined });
  const line: MenuEntry = { kind: "separator" };
  assert.deepEqual(ids(withGroup([entry("new"), line, entry("cut")], [entry("run")])), ["new", "-", "run", "-", "cut"]);
  assert.deepEqual(ids(withGroup([entry("new")], [entry("run")])), ["new", "-", "run"]);
  assert.deepEqual(ids(withGroup([entry("new"), line], [])), ["new", "-"]);
});
