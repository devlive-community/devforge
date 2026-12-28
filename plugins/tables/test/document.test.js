import assert from "node:assert/strict";
import { test } from "node:test";

import * as d from "../ui/table/document.js";

const values = (table) => table.rows.map((row) => row.cells.map(d.valueOf));

test("every text is written back as it was", () => {
  for (const text of ["", "a", "a,b\n", "a,b\r\n1,\"x, \"\"y\"\"\"\r\n", "\ufeffa,b\n\n1,2", "a,\n", "a,", '"open,\n1', '"a"b,c\n', "\n\n", " \"a\",b\rc,d\r"]) {
    for (const delimiter of d.DELIMITERS) assert.equal(d.write(d.parse(text, delimiter)), text, JSON.stringify(text));
  }
});

test("quotes, line breaks and empty cells are read", () => {
  assert.deepEqual(values(d.parse('a,"b ""c"", d"\n"two\nlines",\n', ",")), [["a", 'b "c", d'], ["two\nlines", ""]]);
  assert.deepEqual(values(d.parse("a,", ",")), [["a", ""]]);
  assert.deepEqual(values(d.parse('5" pipe,x', ",")), [['5" pipe', "x"]]);
});

test("a change writes its cell only, in quotes when it needs them or had them", () => {
  const table = d.parse('id,name\n1,"Ann"\n2, "x"\n3', ",");
  assert.ok(d.setCell(table, 1, 1, "Bob"));
  assert.ok(d.setCell(table, 2, 0, "a,b"));
  assert.ok(d.setCell(table, 3, 1, "late"));
  assert.ok(!d.setCell(table, 3, 1, "late"));
  assert.equal(d.write(table), 'id,name\n1,"Bob"\n"a,b", "x"\n3,late');
});

test("the delimiter is guessed from the first lines", () => {
  assert.equal(d.guessDelimiter("a;b;c\n1,5;2;3\n2,5;3;4\n", "x.csv"), ";");
  assert.equal(d.guessDelimiter('a,b\n"1;2;3",4\n', "x.csv"), ",");
  assert.equal(d.guessDelimiter("one\ntwo\n", "x.tsv"), "\t");
  assert.equal(d.guessDelimiter("a|b\n1|2\n", "x.csv"), "|");
});

test("names of columns are told from values", () => {
  const header = (text) => d.hasHeader(d.parse(text, ","));
  assert.ok(header("id,name\n1,a"));
  assert.ok(!header("1,a\n2,b"));
  assert.ok(!header("a,a\n1,2"));
  assert.ok(!header("a,b"));
});

test("rows are sorted by number and filtered, the header aside", () => {
  const table = d.parse("n,s\n10,b\n9,A\n,c\n-1.5,B\nx,d\n", ",");
  const shown = (more) => d.shownRows(table, { header: true, filter: "", sort: null, ...more });
  assert.deepEqual(shown({}), [1, 2, 3, 4, 5]);
  assert.deepEqual(shown({ sort: { column: 0, down: false } }), [4, 2, 1, 5, 3]);
  assert.deepEqual(shown({ sort: { column: 0, down: true } }), [5, 1, 2, 4, 3]);
  assert.deepEqual(shown({ filter: " B" }), [1, 4]);
});

test("rows and columns are added and taken away", () => {
  const table = d.parse("a,b\r\n1,2", ",");
  d.insertRows(table, 2);
  assert.equal(d.write(table), "a,b\r\n1,2\r\n,");
  d.insertColumn(table, 1);
  assert.equal(d.write(table), "a,,b\r\n1,,2\r\n,,");
  d.deleteColumns(table, 0, 1);
  d.deleteRows(table, [2]);
  assert.equal(d.write(table), "b\r\n2");
  const empty = d.parse("", ",");
  d.insertRows(empty, 0);
  assert.equal(d.write(empty), "\n");
});

test("rows of another length are found", () => {
  assert.deepEqual(d.uneven(d.parse("a,b\n1,2\n\n1\n1,2,3\n", ",")), [3, 4]);
  assert.deepEqual(d.uneven(d.parse("a,b\n1,2\n", ",")), []);
});

test("columns have letters", () => {
  assert.deepEqual([0, 25, 26, 701, 702].map(d.letters), ["A", "Z", "AA", "ZZ", "AAA"]);
});

test("cells go through the clipboard", () => {
  const cells = [["a", "b\tc"], ['say "x"', "two\nlines"]];
  assert.deepEqual(d.fromClipboard(d.toClipboard(cells)), cells);
});

test("cells become a Markdown table", () => {
  assert.equal(d.toMarkdown(["a|b", "size"], [["x\ny", "1"], ["", ""], ["z", "2.5"]]), "| a\\|b | size |\n| --- | ---: |\n| x<br>y | 1 |\n|  |  |\n| z | 2.5 |\n");
});

test("chosen numbers are added up", () => {
  assert.deepEqual(d.statistics(["0.1", " 0.2 ", "", "x", "-1"]), { filled: 4, numbers: { count: 3, sum: "-0.7", average: "-0.233333333333", least: "-1", most: "0.2" } });
  assert.equal(d.statistics(["9007199254740993", "1.50"]).numbers.sum, "9007199254740994.5");
  assert.equal(d.statistics(["-0.05", ".05"]).numbers.sum, "0");
  assert.equal(d.statistics(["1e3", "5%"]).numbers.sum, "1005");
  assert.deepEqual(d.statistics(["a", ""]), { filled: 1, numbers: null });
});
