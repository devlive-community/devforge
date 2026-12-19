import assert from "node:assert/strict";
import { test } from "node:test";

import { isWithin } from "./reveal.ts";

test("a path is within the folders above it only", () => {
  assert.equal(isWithin("/w/src/App.java", "/w/src"), true);
  assert.equal(isWithin("/w/src/App.java", "/w"), true);
  assert.equal(isWithin("/w/srcx/App.java", "/w/src"), false);
  assert.equal(isWithin("/w/src", "/w/src"), false);
  assert.equal(isWithin("C:\\w\\src\\A.java", "C:\\w\\src"), true);
});
