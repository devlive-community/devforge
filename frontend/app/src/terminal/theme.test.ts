import assert from "node:assert/strict";
import { test } from "node:test";

import { ansiVariable, terminalTheme } from "./theme.ts";

test("names the token of each ANSI color", () => {
  assert.equal(ansiVariable("red"), "--df-ansi-red");
  assert.equal(ansiVariable("brightMagenta"), "--df-ansi-bright-magenta");
});

test("reads the theme from the tokens and leaves out missing ones", () => {
  const values: Record<string, string> = {
    "--df-surface": " #ffffff",
    "--df-fg": "#1f2329",
    "--df-ansi-bright-blue": "#3b82f6",
  };
  const theme = terminalTheme({ getPropertyValue: (name: string) => values[name] ?? "" });
  assert.deepEqual(theme, {
    background: "#ffffff",
    foreground: "#1f2329",
    cursor: "#1f2329",
    cursorAccent: "#ffffff",
    brightBlue: "#3b82f6",
  });
});
