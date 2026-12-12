import assert from "node:assert/strict";
import { test } from "node:test";

import { percent } from "./model.ts";

test("the percentage is whole and zero without files", () => {
  assert.equal(percent({ root: "/p", state: "indexing", done: 1, total: 3 }), 33);
  assert.equal(percent({ root: "/p", state: "indexing", done: 0, total: 0 }), 0);
  assert.equal(percent({ root: "/p", state: "ready", done: 5, total: 5 }), 100);
});
