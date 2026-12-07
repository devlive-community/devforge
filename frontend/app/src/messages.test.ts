import assert from "node:assert/strict";
import { test } from "node:test";

import { unflatten } from "./messages.ts";

test("nests dotted keys", () => {
  assert.deepEqual(unflatten({ "app.name": "DevForge", "app.empty": "x", "common.close": "Close", top: "t" }), {
    app: { name: "DevForge", empty: "x" },
    common: { close: "Close" },
    top: "t",
  });
});

test("never lets a key overwrite a group or a group overwrite a key", () => {
  assert.deepEqual(unflatten({ "a.b": "x", a: "y" }), { a: { b: "x" } });
  assert.deepEqual(unflatten({ a: "y", "a.b": "x" }), { a: "y" });
});
