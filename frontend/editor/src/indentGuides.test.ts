import assert from "node:assert/strict";
import { test } from "node:test";

import { activeGuide, guidesOf, indentOf, indentStep } from "./indentGuides.ts";

const CODE = ["class A {", "", "  void b() {", "    c();", "", "    d();", "  }", "", "}", "", "x"];
const lineAt = (number: number) => CODE[number - 1] ?? null;
const guides = (number: number) => guidesOf(lineAt, number, 2, 4);

test("tabs go to the next stop, and a blank line has no indent", () => {
  assert.equal(indentOf(" \tx", 4), 4);
  assert.equal(indentOf("  \t", 4), null);
});

test("the step is the one seen most often", () => {
  assert.equal(indentStep(CODE, 4), 2);
  assert.equal(indentStep(["a", "\tb"], 4), 4);
  assert.equal(indentStep(["/*", " * a", " */", "b"], 4), 4);
});

test("blank lines have the guides of the block around them", () => {
  assert.deepEqual(CODE.map((_, i) => guides(i + 1)), [0, 1, 1, 2, 2, 2, 1, 1, 0, 0, 0]);
});

test("the block of the cursor is marked, from its first line and its last too", () => {
  const inner = { guide: 1, from: 4, to: 6 };
  for (const line of [3, 4, 5, 6, 7]) assert.deepEqual(activeGuide(guides, line, CODE.length), inner, `line ${line}`);
  assert.deepEqual(activeGuide(guides, 1, CODE.length), { guide: 0, from: 2, to: 8 });
  assert.equal(activeGuide(guides, 11, CODE.length), null);
});
