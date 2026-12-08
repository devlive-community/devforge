import assert from "node:assert/strict";
import { test } from "node:test";

import { formatKeybinding, keystrokes } from "./format.ts";

test("writes keybindings the way each system does", () => {
  assert.equal(formatKeybinding("CmdOrCtrl+O", false), "Ctrl+O");
  assert.equal(formatKeybinding("CmdOrCtrl+Shift+O", true), "⌘⇧O");
  assert.equal(formatKeybinding("Alt+F4", false), "Alt+F4");
  // The core's own spelling: Ctrl, Alt, Shift, Cmd, in that order.
  assert.equal(formatKeybinding("Ctrl+Alt+Shift+Cmd+Up", true), "⌃⌥⇧⌘↑");
  assert.equal(formatKeybinding("Ctrl+Plus", false), "Ctrl+Plus");
  assert.equal(formatKeybinding("Ctrl++", true), "⌃+");
});

test("writes chords as their keystrokes", () => {
  assert.equal(formatKeybinding("Ctrl+K Ctrl+C", false), "Ctrl+K Ctrl+C");
  assert.deepEqual(keystrokes("Cmd+K Cmd+C", true), ["⌘K", "⌘C"]);
});
