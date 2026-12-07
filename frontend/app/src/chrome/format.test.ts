import assert from "node:assert/strict";
import { test } from "node:test";

import { formatKeybinding } from "./format.ts";

test("writes keybindings the way each system does", () => {
  assert.equal(formatKeybinding("CmdOrCtrl+O", false), "Ctrl+O");
  assert.equal(formatKeybinding("CmdOrCtrl+Shift+O", true), "⌘⇧O");
  assert.equal(formatKeybinding("Alt+F4", false), "Alt+F4");
});
