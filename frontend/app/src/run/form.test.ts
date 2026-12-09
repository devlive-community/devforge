import assert from "node:assert/strict";
import { test } from "node:test";

import { defaultsOf, fieldsOf, uniqueName } from "./form.ts";

const schema = {
  type: "object",
  properties: {
    zeta: { type: "string" },
    args: { type: "array", items: { type: "string" }, default: [], "x-order": 2 },
    main: { type: "string", "x-order": 1 },
    alpha: { type: "boolean", default: true },
  },
  required: ["main"],
};

test("fields come in their order, then by key", () => {
  assert.deepEqual(
    fieldsOf(schema).map((f) => [f.key, f.required]),
    [
      ["main", true],
      ["args", false],
      ["alpha", false],
      ["zeta", false],
    ],
  );
});

test("a new configuration takes the defaults", () => {
  assert.deepEqual(defaultsOf(schema), { args: [], alpha: true });
});

test("names are made unique", () => {
  assert.equal(uniqueName("App", []), "App");
  assert.equal(uniqueName("App", ["App", "App (2)"]), "App (3)");
});
