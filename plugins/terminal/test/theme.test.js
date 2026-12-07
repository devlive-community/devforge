import assert from "node:assert/strict";
import { test } from "node:test";

import { ansiVariable, terminalTheme } from "../ui/theme.js";

test("names the design variable of each ANSI color", () => {
  assert.equal(ansiVariable("red"), "--df-ansi-red");
  assert.equal(ansiVariable("brightMagenta"), "--df-ansi-bright-magenta");
});

test("reads the theme from the design variables and leaves out missing ones", () => {
  /** @type {Record<string, string>} */
  const values = { "--df-surface": " #ffffff", "--df-fg": "#1f2329", "--df-ansi-bright-blue": "#3b82f6" };
  const theme = terminalTheme({ getPropertyValue: (name) => values[name] ?? "" });
  assert.deepEqual(theme, {
    background: "#ffffff",
    foreground: "#1f2329",
    cursor: "#1f2329",
    cursorAccent: "#ffffff",
    brightBlue: "#3b82f6",
  });
});
