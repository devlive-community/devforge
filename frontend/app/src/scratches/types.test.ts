import assert from "node:assert/strict";
import { test } from "node:test";

import { scratchTypes } from "./types.ts";

const names = (query: string) => scratchTypes(query).map(({ name }) => name);

test("kinds are found by name or ending, and any other ending can be used", () => {
  assert.equal(names("")[0], "Text");
  assert.deepEqual(names(".sql"), ["SQL"]);
  assert.deepEqual(names("yaml"), ["YAML"]);
  assert.deepEqual(names("toml"), [".toml"]);
  assert.deepEqual(names("mark"), ["Markdown", ".mark"]);
  assert.deepEqual(names("no such/thing"), []);
});
