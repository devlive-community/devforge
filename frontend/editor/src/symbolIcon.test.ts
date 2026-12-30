import assert from "node:assert/strict";
import { test } from "node:test";

import { symbolLook } from "./symbolIcon.ts";

test("what is another thing in code looks different", () => {
  const kinds = ["class", "struct", "interface", "enum", "method", "function", "constructor", "field", "property", "variable", "constant", "enumMember", "typeParameter", "keyword", "module", "snippet", "text"];
  const looks = kinds.map((kind) => JSON.stringify(symbolLook(kind)));
  assert.equal(new Set(looks).size, kinds.length);
  assert.deepEqual(symbolLook("toString"), symbolLook("nobody knows it"));
});
