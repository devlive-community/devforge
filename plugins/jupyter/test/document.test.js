import assert from "node:assert/strict";
import { test } from "node:test";

import { append, change, codeName, insert, kernelOf, lines, move, parse, print, remove, shown, withKernel } from "../ui/notebook/document.js";

// As Jupyter writes it, but for a cell another program wrote its own way.
const FILE = `{
 "cells": [
  {
   "cell_type": "markdown",
   "id": "aa",
   "metadata": {},
   "source": [
    "# Títle, [\\"x\\"]\\n",
    "text"
   ]
  },
  {"source": "1+1", "cell_type": "code", "metadata": {"b": 1.0, "a": {}}, "id": "bb", "outputs": [], "execution_count": 3}
 ],
 "metadata": {
  "kernelspec": {
   "display_name": "Python 3",
   "language": "python",
   "name": "python3"
  }
 },
 "nbformat": 4,
 "nbformat_minor": 5
}
`;

test("a notebook nobody changed keeps its text", () => {
  const notebook = parse(FILE);
  assert.equal(print(notebook), FILE);
  assert.deepEqual(notebook.cells.map(({ key, type, source }) => [key, type, source]), [
    ["aa", "markdown", '# Títle, ["x"]\ntext'],
    ["bb", "code", "1+1"],
  ]);
  for (const text of ['{"nbformat":4,"metadata":{},"cells":[]}', '{"cells": [{"cell_type": "raw", "source": "a"}, {"cell_type": "raw", "source": "b"}], "nbformat": 4}']) {
    assert.equal(print(parse(text)), text);
  }
});

test("only the changed cell is written anew, as Jupyter does", () => {
  const notebook = change(parse(FILE), "aa", { source: "one\ntwo\n" });
  const expected = FILE.replace('    "# Títle, [\\"x\\"]\\n",\n    "text"', '    "one\\n",\n    "two\\n"');
  assert.equal(print(notebook), expected);
  const run = change(notebook, "bb", { count: 4, outputs: [{ output_type: "stream", name: "stdout", text: "a\nb" }] });
  assert.ok(
    print(run).includes(`  {
   "cell_type": "code",
   "execution_count": 4,
   "id": "bb",
   "metadata": {
    "a": {},
    "b": 1
   },
   "outputs": [
    {
     "name": "stdout",
     "output_type": "stream",
     "text": [
      "a\\n",
      "b"
     ]
    }
   ],
   "source": [
    "1+1"
   ]
  }
 ],`),
  );
});

test("cells are added, moved, retyped and removed", () => {
  const [added, key] = insert(parse(FILE), 1, "code", "x");
  assert.deepEqual(added.cells.map((cell) => cell.key), ["aa", key, "bb"]);
  assert.equal(JSON.parse(print(added)).cells[1].id, key);
  assert.deepEqual(move(added, key, 1).cells.map((cell) => cell.key), ["aa", "bb", key]);
  assert.equal(move(added, "aa", -1), added);
  assert.equal(print(remove(added, key)), FILE);
  const text = JSON.parse(print(change(added, key, { type: "markdown" }))).cells[1];
  assert.deepEqual(text, { cell_type: "markdown", id: key, metadata: {}, source: ["x"] });
  const none = remove(remove(parse(FILE), "aa"), "bb");
  assert.deepEqual(JSON.parse(print(none)).cells, []);
  // Older notebooks have no ids, and get none.
  const [old] = insert(parse(FILE.replace('"nbformat_minor": 5', '"nbformat_minor": 4')), 0, "raw");
  assert.equal("id" in JSON.parse(print(old)).cells[0], false);
});

test("cells keep their keys when the text changes elsewhere", () => {
  const plain = FILE.replace(/ +"id": "aa",\n/, "").replace('"id": "bb", ', "");
  const first = parse(plain);
  const keys = first.cells.map((cell) => cell.key);
  assert.equal(new Set(keys).size, 2);
  assert.deepEqual(parse(plain.replace("1+1", "1+2"), first).cells.map((cell) => cell.key), keys);
  const swapped = parse(print(move(first, keys[0], 1)), first);
  assert.deepEqual(swapped.cells.map((cell) => cell.key), [keys[1], keys[0]]);
  assert.equal(new Set(parse(FILE.replace('"bb"', '"aa"')).cells.map((cell) => cell.key)).size, 2, "an id given twice");
});

test("what is no notebook is told, and an empty file is a new one", () => {
  for (const text of ["{", "[]", "null", '{"cells": 1, "nbformat": 4}', '{"cells": [], "nbformat": 3}', `<<<<<<< a\n${FILE}`]) assert.equal(parse(text), null);
  const made = parse(" \n");
  assert.deepEqual(made.cells.map((cell) => cell.type), ["code"]);
  assert.equal(JSON.parse(print(made)).nbformat_minor, 5);
});

test("a notebook names its kernel", () => {
  const notebook = parse(FILE);
  assert.deepEqual(kernelOf(notebook), { language: "python", spec: "python3" });
  assert.equal(codeName(notebook), "cell.py");
  assert.equal(withKernel(notebook, { spec: "python3", name: "Python 3.11", language: "python" }), notebook);
  const other = withKernel(notebook, { spec: "ir", name: "R", language: "r" });
  assert.equal(print(other), FILE.replace("Python 3", "R").replace('"python"', '"r"').replace('"python3"', '"ir"'));
  assert.equal(codeName(other), "cell.r");
});

test("printed text continues, and progress bars write over themselves", () => {
  const out = (text, name = "stdout") => ({ output_type: "stream", name, text });
  let outputs = append([], out("a\n10%"));
  outputs = append(outputs, out("\r20%"));
  outputs = append(outputs, out("\r100%\n"));
  outputs = append(outputs, out("bad", "stderr"));
  assert.deepEqual(outputs, [out("a\n100%\n"), out("bad", "stderr")]);
  assert.deepEqual(append([out("abc")], out("\rx")), [out("xbc")]);
  assert.deepEqual(append([out("a\r\n")], out("b")), [out("a\r\nb")]);
  assert.deepEqual(lines("a\n\nb"), ["a\n", "\n", "b"]);
  assert.deepEqual(lines(""), []);
});

test("the richest way without scripts shows an output", () => {
  assert.deepEqual(shown({ "text/plain": ["a", "b"] }), { kind: "text", value: "ab", scripts: false });
  assert.equal(shown({ "text/plain": "x", "text/html": "<b>x</b>" }).kind, "html");
  assert.equal(shown({ "text/plain": "x", "image/png": "QUJD\n" }).value, "data:image/png;base64,QUJD");
  assert.deepEqual(shown({ "text/plain": "Figure", "text/html": "<div></div><script>draw()</script>" }), { kind: "text", value: "Figure", scripts: true });
  assert.equal(shown({ "text/html": "<script>draw()</script>", "image/png": "QUJD" }).kind, "picture");
});
