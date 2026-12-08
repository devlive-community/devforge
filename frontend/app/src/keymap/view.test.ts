import assert from "node:assert/strict";
import { test } from "node:test";

import { clash, clashes, conflicting, filterActions, type KeymapAction } from "./view.ts";

const action = (id: string, text: string, keybindings: string[], location = "File"): KeymapAction => ({
  id,
  plugin: "org.devlive.devforge.platform",
  text,
  location,
  keybindings,
  defaults: keybindings,
  customized: false,
});

const actions = [
  action("save", "Save All", ["Cmd+S"]),
  action("open", "Open…", ["Cmd+O"]),
  action("comment", "Comment", ["Cmd+K Cmd+C"], "Edit"),
  action("kill", "Kill", ["Cmd+K"], ""),
];

test("finds sequences that cannot both run", () => {
  assert.equal(clash("Cmd+K", "Cmd+K Cmd+C"), true);
  assert.equal(clash("Cmd+K Cmd+C", "Cmd+K"), true);
  assert.equal(clash("Cmd+K", "Cmd+KK"), false);
  assert.deepEqual(
    clashes(actions, "open", "Cmd+K").map((a) => a.id),
    ["comment", "kill"],
  );
  assert.deepEqual(clashes(actions, "save", "Cmd+S"), []);
  const view = { actions, conflicts: [{ sequence: "Cmd+K", actions: ["comment", "kill"] }] };
  assert.deepEqual([...conflicting(view, "comment")], ["Cmd+K Cmd+C"]);
  assert.deepEqual([...conflicting(view, "save")], []);
});

test("filters actions by text, menus, id and keys", () => {
  assert.deepEqual(
    filterActions(actions, "edit", true).map((a) => a.id),
    ["comment"],
  );
  assert.deepEqual(
    filterActions(actions, "⌘o", true).map((a) => a.id),
    ["open"],
  );
  assert.equal(filterActions(actions, "  ", false).length, 4);
});
