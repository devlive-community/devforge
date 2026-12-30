import assert from "node:assert/strict";
import { test } from "node:test";

import { scratchTypes } from "./types.ts";

const LANGUAGES = [
  { id: "gitignore", name: ".gitignore", extensions: [] },
  { id: "markdown", name: "Markdown", extensions: [".md", ".markdown"] },
  { id: "sql", name: "SQL", extensions: [".sql", ".ddl"] },
  { id: "yaml", name: "YAML", extensions: [".yaml", ".yml"] },
];
const names = (query: string) => scratchTypes(query, LANGUAGES).map(({ name }) => name);

test("kinds are found by name or ending, and any other ending can be used", () => {
  assert.deepEqual(names(""), ["Text", "Markdown", "SQL", "YAML"]);
  assert.deepEqual(names(".sql"), ["SQL"]);
  assert.deepEqual(names("yaml"), ["YAML"]);
  assert.deepEqual(names("toml"), [".toml"]);
  assert.deepEqual(names("mark"), ["Markdown", ".mark"]);
  assert.deepEqual(names("no such/thing"), []);
});
