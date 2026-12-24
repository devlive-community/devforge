import assert from "node:assert/strict";
import { test } from "node:test";

import { isPicture, previewKind } from "./kinds.ts";
import { arrange, parseTable, separatorOf } from "./table.ts";

const cells = (text: string) => parseTable(text).map((row) => row.cells);

test("values are told apart, quoted ones with all that is in them", () => {
  assert.deepEqual(cells("a,b\r\n1,\r\n"), [["a", "b"], ["1", ""]]);
  assert.deepEqual(cells('name,note\n"Lee, Ann","says ""hi""\nand goes"\nBo,x'), [
    ["name", "note"],
    ["Lee, Ann", 'says "hi"\nand goes'],
    ["Bo", "x"],
  ]);
  assert.deepEqual(parseTable('a\n"b\nc"\n\nd').map((row) => row.line), [0, 1, 4]);
  // A quote never closed takes the rest, and ends.
  assert.deepEqual(cells('a,"b\nc'), [["a", "b\nc"]]);
  assert.deepEqual(cells(""), []);
});

test("the separator is the one the first line uses", () => {
  assert.equal(separatorOf('"a,b,c";d;e\n1,2,3,4'), ";");
  assert.equal(separatorOf("a\tb"), "\t");
  assert.equal(separatorOf("alone\n"), ",");
});

test("rows are filtered, and ordered by number or by text", () => {
  const rows = parseTable("b,10\na,9\n,\nC,-1\nd,");
  const first = (column: number | null, descending = false, words: string[] = []) => arrange(rows, words, column, descending).map((r) => r.cells[0]);
  assert.deepEqual(first(1), ["C", "a", "b", "", "d"]);
  assert.deepEqual(first(1, true), ["b", "a", "C", "", "d"]);
  assert.deepEqual(first(0), ["a", "b", "C", "d", ""]);
  assert.deepEqual(first(null, false, ["1"]), ["b", "C"]);
});

test("files are shown by what they are", () => {
  assert.equal(previewKind("/w/README.md"), "markdown");
  assert.equal(previewKind("/w/a.CSV"), "table");
  assert.equal(previewKind("/w/a.svg"), "drawing");
  assert.equal(previewKind("/w/a.java"), null);
  assert.ok(isPicture("/w/a.JPEG") && !isPicture("/w/a.svg") && !isPicture("/w/png"));
});
