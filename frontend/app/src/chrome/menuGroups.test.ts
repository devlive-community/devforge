import assert from "node:assert/strict";
import { test } from "node:test";

import type { MenuEntry } from "@devforge/ui";

import type { MenuNode } from "./menu.ts";
import { withGroup, without } from "./menuGroups.ts";

const ids = (entries: MenuEntry[]) => entries.map((entry) => (entry.kind === "separator" ? "-" : entry.id));

test("added entries go after the first group", () => {
  const entry = (id: string): MenuEntry => ({ kind: "item", id, label: id, onSelect: () => undefined });
  const line: MenuEntry = { kind: "separator" };
  assert.deepEqual(ids(withGroup([entry("new"), line, entry("cut")], [entry("run")])), ["new", "-", "run", "-", "cut"]);
  assert.deepEqual(ids(withGroup([entry("new")], [entry("run")])), ["new", "-", "run"]);
  assert.deepEqual(ids(withGroup([entry("new"), line], [])), ["new", "-"]);
});

test("a group left empty leaves no separator behind", () => {
  const action = (id: string): MenuNode => ({ kind: "action", id, plugin: "p", text: id, role: null, enabled: true, keybinding: null });
  const line: MenuNode = { kind: "separator" };
  const left = (menu: MenuNode[], ...gone: string[]) => without(menu, gone).map((node) => (node.kind === "separator" ? "-" : node.id));
  const menu = [action("cut"), line, action("run"), action("debug"), line, action("log")];
  assert.deepEqual(left(menu, "run", "debug"), ["cut", "-", "log"]);
  assert.deepEqual(left(menu, "cut", "log"), ["run", "debug"]);
  assert.deepEqual(left(menu), ["cut", "-", "run", "debug", "-", "log"]);
});
