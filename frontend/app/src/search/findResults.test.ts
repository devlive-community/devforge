import assert from "node:assert/strict";
import { test } from "node:test";

import { rows, segments, splitPath, type FileMatches } from "./findResults.ts";

test("marks the matched runs of a preview", () => {
  assert.deepEqual(segments({ line: 0, preview: "let user = users;", previewStart: 4, ranges: [[8, 12], [15, 19]] }), [
    { text: "let ", marked: false },
    { text: "user", marked: true },
    { text: " = ", marked: false },
    { text: "user", marked: true },
    { text: "s;", marked: false },
  ]);
});

test("drops ranges outside a cut preview", () => {
  assert.deepEqual(segments({ line: 0, preview: "abcdef", previewStart: 10, ranges: [[2, 4], [9, 12], [15, 30]] }), [
    { text: "ab", marked: true },
    { text: "cde", marked: false },
    { text: "f", marked: true },
  ]);
});

test("lists each file before its lines", () => {
  const file: FileMatches = { path: "/p/a.txt", relative: "a.txt", lines: [{ line: 1, preview: "x", previewStart: 0, ranges: [[0, 1]] }] };
  assert.deepEqual(
    rows([file]).map((row) => row.kind),
    ["file", "line"],
  );
});

test("splits a relative path", () => {
  assert.deepEqual(splitPath("src/main/App.java"), { name: "App.java", folder: "src/main" });
  assert.deepEqual(splitPath("pom.xml"), { name: "pom.xml", folder: "" });
});
