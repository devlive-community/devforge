import assert from "node:assert/strict";
import { test } from "node:test";

import type { MenuEntry } from "./MenuBar.tsx";
import { matching } from "./menuSearch.ts";

const item = (label: string): MenuEntry => ({ kind: "item", id: label, label, onSelect: () => {} });
const menu: MenuEntry[] = [
  item("File"),
  { kind: "separator" },
  item("Go File"),
  { kind: "submenu", id: "ignore", label: "Ignore File", children: [item("Go"), item("Java")] },
];
const names = (query: string) => matching(menu, query).map((entry) => (entry.kind === "separator" ? "-" : entry.label));

test("a menu without a query stays as it is", () => {
  assert.equal(matching(menu, "  "), menu);
});

test("items are found by every word, in submenus too, the best name first", () => {
  assert.deepEqual(names("fi"), ["File", "Go File", "Go", "Java"]);
  assert.deepEqual(names("go"), ["Go File", "Go"]);
  assert.deepEqual(names("ignore java"), ["Java"]);
  assert.deepEqual(names("rust"), []);
});
