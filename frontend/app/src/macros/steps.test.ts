import assert from "node:assert/strict";
import { test } from "node:test";

import { summary } from "./steps.ts";

test("steps read as keys, texts and words", () => {
  const steps = [
    { kind: "key", key: "ArrowDown", keyCode: 40 },
    { kind: "key", key: "ArrowDown", keyCode: 40 },
    { kind: "key", key: "ArrowRight", keyCode: 39, shift: true, alt: true },
    { kind: "text", text: "a\nb" },
    { kind: "copy" },
    { kind: "command", command: "expandSelection" },
  ] as const;
  const word = (kind: string) => `<${kind}>`;
  assert.equal(summary(steps, true, word), "↓ ×2  ⌥⇧→  “a↵b”  <copy>  <expandSelection>");
  assert.equal(summary(steps, false, word), "↓ ×2  Alt+Shift+→  “a↵b”  <copy>  <expandSelection>");
});
