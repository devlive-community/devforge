import assert from "node:assert/strict";
import { test } from "node:test";

import { abbreviationAt, someStartWith, templateOptions } from "./templates.ts";

const words = new Set(["sout", "fori", "psvm"]);

test("Tab expands a whole abbreviation that is not a member", () => {
  assert.equal(abbreviationAt("    sout", "", words), "sout");
  assert.equal(abbreviationAt("x = fori", ");", words), "fori");
  assert.equal(abbreviationAt("    sou", "", words), null);
  assert.equal(abbreviationAt("    xsout", "", words), null);
  assert.equal(abbreviationAt("System.sout", "", words), null);
  assert.equal(abbreviationAt("    sout", "x", words), null);
  assert.equal(abbreviationAt("    ", "", words), null);
});

test("templates are listed by prefix, below the language's suggestions", () => {
  assert.equal(someStartWith(words, "SO"), true);
  assert.equal(someStartWith(words, "x"), false);
  const [option] = templateOptions([{ abbreviation: "sout", description: "Print", snippet: "print(${0});" }]);
  assert.equal(option?.label, "sout");
  assert.equal(option?.detail, "Print");
  assert.equal(option?.boost, -1);
  assert.equal(typeof option?.apply, "function");
});
