import assert from "node:assert/strict";
import { test } from "node:test";

import { KeyDispatcher, keystroke, typesText, type KeyPress } from "./keys.ts";

const press = (code: string, mods: Partial<KeyPress> = {}, key = ""): KeyPress => ({
  key,
  code,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...mods,
});

test("writes presses the way the core writes keystrokes", () => {
  assert.equal(keystroke(press("KeyS", { metaKey: true })), "Cmd+S");
  assert.equal(keystroke(press("KeyO", { ctrlKey: true, shiftKey: true, altKey: true })), "Ctrl+Alt+Shift+O");
  // Option on macOS types another character; the key is still the one pressed.
  assert.equal(keystroke(press("KeyF", { altKey: true }, "ƒ")), "Alt+F");
  assert.equal(keystroke(press("ArrowUp")), "Up");
  assert.equal(keystroke(press("F12", { shiftKey: true })), "Shift+F12");
  assert.equal(keystroke(press("Comma", { metaKey: true })), "Cmd+,");
  assert.equal(keystroke(press("Digit1", { ctrlKey: true })), "Ctrl+1");
  assert.equal(keystroke(press("ShiftLeft", { shiftKey: true })), null);
  assert.equal(keystroke(press("", {}, "k")), "K");
});

test("tells keystrokes that type text from commands", () => {
  assert.equal(typesText("K"), true);
  assert.equal(typesText("Shift+K"), true);
  assert.equal(typesText("Enter"), true);
  assert.equal(typesText("Ctrl+K"), false);
  assert.equal(typesText("Shift+F6"), false);
});

test("runs single keystrokes and chords, leaving native ones and typing alone", () => {
  const keys = new KeyDispatcher(1000);
  keys.setBindings([
    { sequence: "Cmd+S", action: "save", native: true },
    { sequence: "Ctrl+Alt+S", action: "settings", native: false },
    { sequence: "Ctrl+K Ctrl+C", action: "comment", native: false },
    { sequence: "F2", action: "next-error", native: false },
    { sequence: "K", action: "plain", native: false },
  ]);
  assert.deepEqual(keys.feed("Cmd+S", 0, false), { kind: "none" });
  assert.deepEqual(keys.feed("Ctrl+Alt+S", 0, true), { kind: "run", action: "settings" });
  assert.deepEqual(keys.feed("F2", 0, true), { kind: "run", action: "next-error" });
  assert.deepEqual(keys.feed("K", 0, true), { kind: "none" });
  assert.deepEqual(keys.feed("K", 0, false), { kind: "run", action: "plain" });

  assert.deepEqual(keys.feed("Ctrl+K", 10, true), { kind: "pending", prefix: "Ctrl+K" });
  assert.deepEqual(keys.feed("Ctrl+C", 500, true), { kind: "run", action: "comment" });
  // A second keystroke that completes nothing is swallowed, not typed.
  keys.feed("Ctrl+K", 0, false);
  assert.deepEqual(keys.feed("X", 100, true), { kind: "swallow" });
  // Too late: the chord was given up and the keystroke counts on its own.
  keys.feed("Ctrl+K", 0, false);
  assert.deepEqual(keys.feed("F2", 5000, false), { kind: "run", action: "next-error" });
  keys.feed("Ctrl+K", 0, false);
  keys.reset();
  assert.deepEqual(keys.feed("Ctrl+C", 10, false), { kind: "none" });
});
