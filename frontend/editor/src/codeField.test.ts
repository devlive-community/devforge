import assert from "node:assert/strict";
import { test } from "node:test";

import { colorMarks, fieldCompletions, visibleRange } from "./codeField.ts";

test("colors past the end of the text are left out", () => {
  const marks = colorMarks([{ style: "keyword", spans: [0, 6, 8, 20] }, { style: "string", spans: [7, 9] }], 10);
  const found: [number, number, string][] = [];
  marks.between(0, 10, (from, to, mark) => void found.push([from, to, mark.spec.class as string]));
  assert.deepEqual(found, [
    [0, 6, "cm-df-hl-keyword"],
    [7, 9, "cm-df-hl-string"],
  ]);
});

test("completions replace the word typed", () => {
  const list = fieldCompletions([{ label: "users", insert: '"users"', from: 14, to: 16, kind: "class", detail: "app" }], 16);
  assert.equal(list?.from, 14);
  assert.equal(list?.options[0]?.label, "users");
  assert.equal(list?.options[0]?.apply, '"users"');
  assert.equal(fieldCompletions([], 3), null);
});

test("a mistake between two characters is marked on one of them", () => {
  assert.deepEqual(visibleRange("for x\ny", 5, 5), { from: 4, to: 5 });
  assert.deepEqual(visibleRange("for x\ny", 6, 6), { from: 6, to: 7 });
  assert.deepEqual(visibleRange("abc", 1, 9), { from: 1, to: 3 });
  assert.deepEqual(visibleRange("", 4, 4), { from: 0, to: 0 });
});
