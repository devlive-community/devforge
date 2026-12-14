import assert from "node:assert/strict";
import { test } from "node:test";

import type { Target } from "@devforge/editor";

import { placeRows } from "./placeRows.ts";

const at = (path: string, line: number, character = 0, preview?: string): Target => ({
  path,
  range: { start: { line, character }, end: { line, character: character + 1 } },
  ...(preview === undefined ? {} : { preview }),
});

test("places are listed by file then line, each once", () => {
  const rows = placeRows([
    at("/p/src/b/Two.java", 9, 4, "void run() {"),
    at("/p/src/a/One.java", 20),
    at("/p/src/a/One.java", 3),
    at("/p/src/b/Two.java", 9, 4, "void run() {"),
  ]);
  assert.deepEqual(
    rows.map((r) => [r.name, r.folder, r.line, r.preview]),
    [
      ["One.java", "/p/src/a", 4, ""],
      ["One.java", "/p/src/a", 21, ""],
      ["Two.java", "/p/src/b", 10, "void run() {"],
    ],
  );
});

test("Windows paths are split at backslashes", () => {
  const [row] = placeRows([at("C:\\p\\One.java", 0)]);
  assert.equal(row?.name, "One.java");
  assert.equal(row?.folder, "C:\\p");
});
