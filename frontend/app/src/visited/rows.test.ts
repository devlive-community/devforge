import assert from "node:assert/strict";
import { test } from "node:test";

import { bookmarkRows, firstRow, recentRows } from "./rows.ts";

const file = (name: string, openedAt: number, editedAt: number | null) => ({ path: `/p/src/${name}`, name, folder: "src", openedAt, editedAt });
const files = [file("C.java", 3, 1), file("B.java", 2, null), file("A.java", 1, 2)];

test("edited files are in the order they were edited", () => {
  assert.deepEqual(recentRows(files, false, "").map((row) => row.name), ["C.java", "B.java", "A.java"]);
  assert.deepEqual(recentRows(files, true, "").map((row) => row.name), ["A.java", "C.java"]);
  assert.deepEqual(recentRows(files, false, "SRC b.").map((row) => row.name), ["B.java"]);
});

test("the list starts on the file before the one shown", () => {
  const rows = recentRows(files, false, "");
  assert.equal(firstRow(rows, "/p/src/C.java"), 1);
  assert.equal(firstRow(rows, undefined), 0);
  assert.equal(firstRow(rows.slice(0, 1), "/p/src/C.java"), 0);
});

test("bookmarks are found by their line's text", () => {
  const marked = [{ path: "/p/a", name: "a", folder: "", exists: true, items: [{ line: 1, text: "one" }, { line: 5, text: "five" }] }];
  assert.deepEqual(bookmarkRows(marked, "fi").map((row) => row.line), [5]);
  assert.equal(bookmarkRows(marked, "").length, 2);
});
