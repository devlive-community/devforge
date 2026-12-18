import assert from "node:assert/strict";
import { test } from "node:test";

import { defaultsOf, fieldsOf, groupChoices, uniqueName } from "./fields.ts";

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

test("choices are filtered by every word and kept by group", () => {
  const choices = [
    { value: "web", label: "Spring Web", group: "Web" },
    { value: "jpa", label: "Spring Data JPA", group: "SQL" },
    { value: "webflux", label: "Spring Reactive Web", group: "Web" },
    { value: "lombok" },
  ];
  assert.deepEqual(
    groupChoices(choices, "").map((g) => [g.name, g.choices.map((c) => c.value)]),
    [["Web", ["web", "webflux"]], ["SQL", ["jpa"]], [null, ["lombok"]]],
  );
  assert.deepEqual(
    groupChoices(choices, "spring WEB").map((g) => g.choices.map((c) => c.value)),
    [["web", "webflux"]],
  );
});
